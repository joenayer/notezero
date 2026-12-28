//! Linux GTK 3 Tab Productivity & Protection Suite:
//! - Reopen Closed Tab (`Ctrl+Shift+T`) with bounded RAM budget (`core::load_progress`)
//! - Toggle Read-Only (`Ctrl+Alt+R`)
//! - Copy Active Tab File Path
//! - Close Other Tabs & Close Tabs to Right (preserving dirty tabs safely)

use std::ffi::{c_int, c_uint};

use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::find_in_files::is_tab_unsaved;
use notezero::core::load_progress::{
    evict_closed_tab_budget, retain_closed_tab_snapshot, MAX_CLOSED_TABS_TOTAL_BYTES,
    MAX_CLOSED_TAB_TEXT_BYTES,
};

use crate::linux::gtk_ffi::GPointer;
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::{large_file_gtk, session_io, watch_and_compare_gtk, LinuxApp};

#[path = "tab_ops_helpers_gtk.rs"]
mod ops_helpers;

use ops_helpers::{
    indices_other_tabs, indices_tabs_to_right, resolve_tab_op_shortcut, ClosedTabSnapshot,
    LinuxTabShortcut,
};

const MAX_CLOSED_TAB_ENTRIES: usize = 16;

#[derive(Debug, Default)]
pub(crate) struct ClosedTabHistory {
    items: Vec<ClosedTabSnapshot>,
}

impl ClosedTabHistory {
    pub(crate) fn push_tab(
        &mut self,
        path: Option<String>,
        title: String,
        dirty: bool,
        text: &str,
        encoding: Encoding,
        eol: LineEnding,
    ) -> bool {
        if path.is_none() && text.is_empty() {
            return false;
        }
        let Some((retained_text, retained_dirty)) =
            retain_closed_tab_snapshot(path.is_some(), dirty, text)
        else {
            return false;
        };
        self.items.push(ClosedTabSnapshot {
            path,
            title,
            text: retained_text,
            dirty: retained_dirty,
            encoding,
            eol,
        });
        evict_closed_tab_budget(
            &mut self.items,
            MAX_CLOSED_TAB_ENTRIES,
            MAX_CLOSED_TABS_TOTAL_BYTES,
            |s| s.text.len(),
        );
        true
    }

    pub(crate) fn pop(&mut self) -> Option<ClosedTabSnapshot> {
        self.items.pop()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }
}

/// Records `app.tabs[idx]` into the bounded closed-tab history before removal.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn record_closed_tab(app: &mut LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let path = tab.path.clone();
    let title = tab.title.clone();
    let mut dirty = is_tab_unsaved(tab.dirty, tab.meta_dirty, false);
    let encoding = tab.encoding;
    let eol = tab.line_ending;

    let text = if path.is_some() && !dirty {
        String::new()
    } else if !tab.fold.collapsed_lines().is_empty() {
        // When folds are active, `src_buf` holds only projected visible lines;
        // `tab.full_text` is the authoritative document including collapsed regions.
        if tab.full_text.len() > MAX_CLOSED_TAB_TEXT_BYTES {
            if path.is_some() {
                dirty = false;
                String::new()
            } else {
                return;
            }
        } else {
            tab.full_text.clone()
        }
    } else if !tab.src_view.is_null() {
        let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
        if src_buf.is_null() {
            String::new()
        } else {
            let chars = (app.gtk.gtk_text_buffer_get_char_count)(src_buf).max(0) as usize;
            let pre_over = tab.stats.bytes > MAX_CLOSED_TAB_TEXT_BYTES
                || chars > MAX_CLOSED_TAB_TEXT_BYTES
                || (tab.stats.bytes == 0 && chars > MAX_CLOSED_TAB_TEXT_BYTES / 4);
            if pre_over {
                if path.is_some() {
                    dirty = false;
                    String::new()
                } else {
                    return;
                }
            } else {
                let raw = app.gtk.read_buffer(src_buf);
                if raw.len() > MAX_CLOSED_TAB_TEXT_BYTES {
                    if path.is_some() {
                        dirty = false;
                        String::new()
                    } else {
                        return;
                    }
                } else {
                    raw
                }
            }
        }
    } else {
        String::new()
    };

    app.closed_tabs
        .push_tab(path, title, dirty, &text, encoding, eol);
}

/// Reopens the most recently closed tab (`Ctrl+Shift+T`), reloading clean files from disk.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn reopen_closed_tab(app: &mut LinuxApp) {
    ops_helpers::reopen_closed_tab_impl(app);
}

/// Toggles Read-Only protection on the active tab (`Ctrl+Alt+R`).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn toggle_read_only_active(app: &mut LinuxApp) {
    ops_helpers::toggle_read_only_active_impl(app);
}

/// Copies the active tab's file path to the GTK default clipboard.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn copy_active_tab_path(app: &mut LinuxApp) {
    ops_helpers::copy_active_tab_path_impl(app);
}

unsafe fn close_clean_tab_indices(app: &mut LinuxApp, mut indices: Vec<usize>) {
    notezero::core::compact_sort_by(&mut indices, |a, b| b.cmp(a));
    indices.dedup();
    let mut closed = 0usize;
    let mut skipped_dirty = 0usize;
    for i in indices {
        if i >= app.tabs.len() {
            continue;
        }
        if is_tab_unsaved(app.tabs[i].dirty, app.tabs[i].meta_dirty, false) {
            skipped_dirty += 1;
            continue;
        }
        record_closed_tab(app, i);
        large_file_gtk::release_and_remove_tab(app, i);
        watch_and_compare_gtk::on_tab_closed(app, i);
        closed += 1;
    }
    if closed > 0 {
        app.last_find_char_offset = None;
        if let Some(next_idx) = app.active_index() {
            app.refresh_reader_and_status(next_idx);
        }
        session_io::mark_session_dirty(app);
    }
    let msg = ops_helpers::format_bulk_close_notice(closed, skipped_dirty);
    set_status_notice(app, &msg);
}

/// Closes all clean tabs except the active tab (never silently discards dirty tabs).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn close_other_tabs(app: &mut LinuxApp) {
    let Some(keep) = app.active_index() else {
        return;
    };
    let targets = indices_other_tabs(app.tabs.len(), keep);
    close_clean_tab_indices(app, targets);
}

/// Closes all clean tabs to the right of the active tab (never silently discards dirty tabs).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn close_tabs_to_right(app: &mut LinuxApp) {
    let Some(keep) = app.active_index() else {
        return;
    };
    let targets = indices_tabs_to_right(app.tabs.len(), keep);
    close_clean_tab_indices(app, targets);
}

/// Handles tab-productivity shortcuts (`Ctrl+Shift+T`, `Ctrl+Alt+R`).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn handle_key_press(
    app: &mut LinuxApp,
    keyval: c_uint,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> bool {
    let Some(sc) = resolve_tab_op_shortcut(keyval, ctrl, shift, alt) else {
        return false;
    };
    if !app.palette_state.is_null() || !app.workspace.quick_open_state.is_null() {
        return false;
    }
    match sc {
        LinuxTabShortcut::ReopenClosedTab => reopen_closed_tab(app),
        LinuxTabShortcut::ToggleReadOnly => toggle_read_only_active(app),
    }
    true
}

/// Computes the wrapped destination tab index for `cycle_tab` (#162).
pub(crate) fn next_tab_index(cur: usize, delta: isize, count: usize) -> Option<usize> {
    if count <= 1 {
        return None;
    }
    let n = count as i128;
    let clamped = cur.min(count - 1) as i128;
    Some((clamped + delta as i128).rem_euclid(n) as usize)
}

/// Focuses the active pane of tab `idx` (`src_view` in Split/Source, `rdr_view` in Reader) (#162).
pub(crate) unsafe fn focus_tab_pane(app: &LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let target = if crate::linux::actions::startup_focus_uses_source(app.mode) {
        tab.src_view
    } else {
        tab.rdr_view
    };
    if !target.is_null() {
        (app.gtk.gtk_widget_grab_focus)(target);
    }
}

/// Returns `true` when a deferred active-tab focus callback should be queued (#165).
pub(crate) fn should_schedule_deferred_focus(
    pending_source_id: u32,
    tab_count: usize,
    overlay_open: bool,
) -> bool {
    pending_source_id == 0 && tab_count > 0 && !overlay_open
}

/// Returns `true` when the deferred focus callback should grab focus on the active tab (#165).
pub(crate) fn should_apply_deferred_focus(overlay_open: bool, active_tab: Option<usize>) -> bool {
    !overlay_open && active_tab.is_some()
}

/// Runs on the next GLib main-loop turn after `switch-page` or tab close completes GTK's
/// internal focus routing, restoring keyboard focus to the active tab's target pane (#165).
unsafe extern "C" fn on_deferred_tab_focus(data: GPointer) -> c_int {
    if data.is_null() {
        return 0;
    }
    let app = &mut *(data as *mut LinuxApp);
    app.pending_focus_source_id = 0;
    let overlay_open = !app.palette_state.is_null() || !app.workspace.quick_open_state.is_null();
    let active_idx = app.active_index();
    if should_apply_deferred_focus(overlay_open, active_idx) {
        if let Some(idx) = active_idx {
            focus_tab_pane(app, idx);
        }
    }
    0
}

/// Schedules a coalesced one-shot focus restore for the active tab on the next GLib
/// main-loop turn (#165).
pub(crate) unsafe fn schedule_focus_active_tab(app: &mut LinuxApp) {
    let overlay_open = !app.palette_state.is_null() || !app.workspace.quick_open_state.is_null();
    if !should_schedule_deferred_focus(app.pending_focus_source_id, app.tabs.len(), overlay_open) {
        return;
    }
    let app_ptr: GPointer = (app as *mut LinuxApp).cast();
    app.pending_focus_source_id = (app.gtk.g_timeout_add)(0, on_deferred_tab_focus, app_ptr);
}

/// Cancels any pending deferred tab-focus timeout on teardown (#165).
pub(crate) unsafe fn cancel_pending_tab_focus(app: &mut LinuxApp) {
    if app.pending_focus_source_id != 0 {
        (app.gtk.g_source_remove)(app.pending_focus_source_id);
        app.pending_focus_source_id = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_tab_history_enforces_budget_and_lifo_order() {
        let mut hist = ClosedTabHistory::default();
        assert!(!hist.push_tab(
            None,
            "Untitled".into(),
            false,
            "",
            Encoding::Utf8,
            LineEnding::Lf
        ));

        // Clean on-disk tab retains 0 bytes of text in RAM.
        assert!(hist.push_tab(
            Some("/tmp/a.md".into()),
            "a.md".into(),
            false,
            "file body should not be retained",
            Encoding::Utf8,
            LineEnding::Lf
        ));
        // Dirty untitled tab retains text.
        assert!(hist.push_tab(
            None,
            "Untitled".into(),
            true,
            "scratch notes",
            Encoding::Utf8,
            LineEnding::Crlf
        ));
        assert_eq!(hist.len(), 2);

        let top = hist.pop();
        assert!(top.is_some());
        if let Some(s) = top {
            assert_eq!(s.text, "scratch notes");
            assert!(s.dirty);
            assert_eq!(s.eol, LineEnding::Crlf);
        }
        let second = hist.pop();
        assert!(second.is_some());
        if let Some(s) = second {
            assert_eq!(s.path.as_deref(), Some("/tmp/a.md"));
            assert!(s.text.is_empty());
            assert!(!s.dirty);
        }

        // Oversized untitled tab (> 4 MiB) is skipped to protect RAM.
        let huge = "x".repeat(MAX_CLOSED_TAB_TEXT_BYTES + 1);
        assert!(!hist.push_tab(
            None,
            "Big".into(),
            true,
            &huge,
            Encoding::Utf8,
            LineEnding::Lf
        ));

        // Pushing > 16 entries evicts oldest.
        for i in 0..20 {
            assert!(hist.push_tab(
                Some(format!("/tmp/f{i}.txt")),
                format!("f{i}.txt"),
                false,
                "",
                Encoding::Utf8,
                LineEnding::Lf
            ));
        }
        assert_eq!(hist.len(), MAX_CLOSED_TAB_ENTRIES);
        assert_eq!(
            hist.pop().and_then(|s| s.path).as_deref(),
            Some("/tmp/f19.txt")
        );
    }

    #[test]
    fn bulk_close_indices_and_shortcut_routing_are_safe() {
        assert_eq!(indices_other_tabs(4, 1), vec![3, 2, 0]);
        assert_eq!(indices_other_tabs(1, 0), Vec::<usize>::new());
        assert_eq!(indices_other_tabs(2, 5), Vec::<usize>::new());
        assert_eq!(indices_tabs_to_right(5, 2), vec![4, 3]);
        assert_eq!(indices_tabs_to_right(3, 2), Vec::<usize>::new());

        assert_eq!(
            resolve_tab_op_shortcut(b'T' as c_uint, true, true, false),
            Some(LinuxTabShortcut::ReopenClosedTab)
        );
        assert_eq!(
            resolve_tab_op_shortcut(b'r' as c_uint, true, false, true),
            Some(LinuxTabShortcut::ToggleReadOnly)
        );
        // Must not conflict with Ctrl+Shift+R (Macro Record), Ctrl+Alt+T (Title Case), or plain Ctrl+T.
        assert_eq!(
            resolve_tab_op_shortcut(b'R' as c_uint, true, true, false),
            None
        );
        assert_eq!(
            resolve_tab_op_shortcut(b't' as c_uint, true, false, true),
            None
        );
        assert_eq!(
            resolve_tab_op_shortcut(b't' as c_uint, true, false, false),
            None
        );
    }

    #[test]
    fn issue_162_cycle_tab_focuses_editor_and_wraps_indices() {
        use notezero::core::settings::ReaderMode;
        assert_eq!(next_tab_index(0, 1, 0), None);
        assert_eq!(next_tab_index(0, 1, 1), None);
        assert_eq!(next_tab_index(0, 1, 3), Some(1));
        assert_eq!(next_tab_index(2, 1, 3), Some(0));
        assert_eq!(next_tab_index(0, -1, 3), Some(2));
        assert_eq!(next_tab_index(1, -1, 3), Some(0));
        assert_eq!(next_tab_index(99, 1, 3), Some(0));
        assert_eq!(next_tab_index(99, -1, 3), Some(1));
        assert_eq!(next_tab_index(1, 0, 3), Some(1));
        assert_eq!(next_tab_index(1, 5, 3), Some(0));
        assert_eq!(next_tab_index(1, -5, 3), Some(2));
        assert!(next_tab_index(0, isize::MAX, 3).is_some_and(|i| i < 3));
        assert!(next_tab_index(0, isize::MIN, 3).is_some_and(|i| i < 3));
        assert!(crate::linux::actions::startup_focus_uses_source(
            ReaderMode::Split
        ));
        assert!(crate::linux::actions::startup_focus_uses_source(
            ReaderMode::Source
        ));
        assert!(!crate::linux::actions::startup_focus_uses_source(
            ReaderMode::Reader
        ));
    }

    #[test]
    fn issue_165_deferred_focus_scheduling_guards() {
        assert!(should_schedule_deferred_focus(0, 1, false));
        assert!(should_schedule_deferred_focus(0, 3, false));
        assert!(!should_schedule_deferred_focus(42, 3, false));
        assert!(!should_schedule_deferred_focus(0, 0, false));
        assert!(!should_schedule_deferred_focus(0, 3, true));
        assert!(should_apply_deferred_focus(false, Some(0)));
        assert!(!should_apply_deferred_focus(true, Some(0)));
        assert!(!should_apply_deferred_focus(false, None));
    }
}
