//! Live external-change detection, safe auto-reload, and conflict diff prompt for open tabs.
//!
//! Invoked both on window focus (`WM_ACTIVATEAPP`) and on a lightweight 2-second Win32 timer
//! so changes written by external AI agents are reflected live without losing scroll position
//! or clobbering unsaved user edits.

use notezero::core::file_watch::{evaluate_external_change, ExternalChangeAction, FileStamp};
use notezero::core::find_in_files::is_tab_unsaved;

use crate::win32::app::AppState;
use crate::win32::parity_features::{prompt_external_conflict, reload_active_tab_from_disk};

/// Checks the active tab's backing file on disk and auto-reloads (when unmodified) or
/// prompts the user to Reload, Compare in Diff Tab, or Keep Local (when dirty).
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
            is_tab_unsaved(tab.dirty, tab.meta_dirty, tab.editor_dirty),
            tab.conflict_notified_stamp,
            tab.missing_notified,
        )
    };

    match action {
        ExternalChangeAction::Unchanged => {}
        ExternalChangeAction::AutoReload(new_stamp) => {
            reload_active_tab_from_disk(state, &path, new_stamp);
        }
        ExternalChangeAction::NotifyConflict(new_stamp) => {
            prompt_external_conflict(state, &path, new_stamp);
        }
        ExternalChangeAction::FileMissing => {
            state.tab_mut().missing_notified = true;
            state.notify_str("File moved or deleted on disk", true);
        }
    }
}
