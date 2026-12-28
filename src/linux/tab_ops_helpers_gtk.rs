//! Pure-Rust and GTK 3 action helpers for `tab_ops_gtk`:
//! - Closed-tab snapshot data model
//! - Bulk-close target index calculation & shortcut routing
//! - Status notice formatting
//! - Reopen Closed Tab, Toggle Read-Only, and Copy Active Tab Path implementations

use std::ffi::c_uint;
use std::path::Path;

use notezero::core::encoding::{Encoding, LineEnding};

use crate::linux::gtk_ffi::cstr;
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::{session_io, LinuxApp};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClosedTabSnapshot {
    pub(crate) path: Option<String>,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) dirty: bool,
    pub(crate) encoding: Encoding,
    pub(crate) eol: LineEnding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinuxTabShortcut {
    ReopenClosedTab,
    ToggleReadOnly,
}

pub(super) fn resolve_tab_op_shortcut(
    keyval: c_uint,
    ctrl: bool,
    shift: bool,
    alt: bool,
) -> Option<LinuxTabShortcut> {
    if !ctrl {
        return None;
    }
    let ch = char::from_u32(keyval).map(|c| c.to_ascii_lowercase());
    match ch {
        Some('t') if shift && !alt => Some(LinuxTabShortcut::ReopenClosedTab),
        Some('r') if !shift && alt => Some(LinuxTabShortcut::ToggleReadOnly),
        _ => None,
    }
}

/// Returns indices of all tabs other than `keep_idx` in descending order for safe removal.
pub(super) fn indices_other_tabs(len: usize, keep_idx: usize) -> Vec<usize> {
    if keep_idx >= len {
        return Vec::new();
    }
    (0..len).rev().filter(|&i| i != keep_idx).collect()
}

/// Returns indices of all tabs strictly to the right of `keep_idx` in descending order.
pub(super) fn indices_tabs_to_right(len: usize, keep_idx: usize) -> Vec<usize> {
    if keep_idx.saturating_add(1) >= len {
        return Vec::new();
    }
    ((keep_idx + 1)..len).rev().collect()
}

/// Formats the status notice summarizing a bulk-close operation.
pub(super) fn format_bulk_close_notice(closed: usize, skipped_dirty: usize) -> String {
    match (closed, skipped_dirty) {
        (0, 0) => "No tabs to close.".to_owned(),
        (0, d) => format!("Skipped {d} unsaved tab(s) — save or close individually."),
        (c, 0) => format!("Closed {c} tab(s)."),
        (c, d) => format!("Closed {c} tab(s); skipped {d} unsaved tab(s)."),
    }
}

/// Formats the status notice when restoring a closed tab from its retained snapshot.
pub(super) fn format_reopen_restored_notice(title: &str, missing_on_disk: bool) -> String {
    let suffix = if missing_on_disk {
        " (file missing on disk; restored unsaved snapshot)"
    } else {
        ""
    };
    format!("Reopened closed tab: {title}{suffix}")
}

/// Reopens the most recently closed tab (`Ctrl+Shift+T`), reloading clean files from disk.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(super) unsafe fn reopen_closed_tab_impl(app: &mut LinuxApp) {
    let Some(snap) = app.closed_tabs.pop() else {
        set_status_notice(app, "No closed tabs to reopen.");
        return;
    };

    if let Some(ref p) = snap.path {
        if !snap.dirty {
            if !Path::new(p).is_file() {
                set_status_notice(
                    app,
                    &format!(
                        "Cannot reopen {}: file no longer exists on disk.",
                        snap.title
                    ),
                );
                return;
            }
            let before = app.tabs.len();
            app.open_path(p);
            let reopened = app.tabs.len() > before
                || app
                    .active_index()
                    .is_some_and(|i| app.tabs[i].path.as_deref() == Some(p.as_str()));
            if reopened {
                set_status_notice(app, &format!("Reopened closed tab: {}", snap.title));
            }
            return;
        }
    }

    app.add_tab(snap.path.clone(), &snap.text, snap.encoding, snap.eol);
    if let Some(new_idx) = app.tabs.len().checked_sub(1) {
        if snap.dirty {
            app.tabs[new_idx].dirty = true;
        }
        app.refresh_reader_and_status(new_idx);
    }
    session_io::mark_session_dirty(app);
    let missing_on_disk = snap
        .path
        .as_deref()
        .is_some_and(|p| !Path::new(p).is_file());
    let msg = format_reopen_restored_notice(&snap.title, missing_on_disk);
    set_status_notice(app, &msg);
}

/// Toggles Read-Only protection on the active tab (`Ctrl+Alt+R`).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(super) unsafe fn toggle_read_only_active_impl(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let next = !app.tabs[idx].read_only;
    app.tabs[idx].read_only = next;
    let src_view = app.tabs[idx].src_view;
    if !src_view.is_null() {
        (app.gtk.gtk_text_view_set_editable)(src_view, if next { 0 } else { 1 });
    }
    app.refresh_reader_and_status(idx);
    let msg = if next {
        "Read-Only enabled."
    } else {
        "Read-Only disabled."
    };
    set_status_notice(app, msg);
}

/// Copies the active tab's file path to the GTK default clipboard.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(super) unsafe fn copy_active_tab_path_impl(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let Some(path) = app.tabs[idx].path.clone() else {
        set_status_notice(app, "Tab is unsaved — no file path to copy.");
        return;
    };
    let display = (app.gtk.gdk_display_get_default)();
    if display.is_null() {
        set_status_notice(app, "Clipboard unavailable.");
        return;
    }
    let clip = (app.gtk.gtk_clipboard_get_default)(display);
    if clip.is_null() {
        set_status_notice(app, "Clipboard unavailable.");
        return;
    }
    let safe_path = cstr(&path);
    (app.gtk.gtk_clipboard_set_text)(clip, safe_path.as_ptr(), -1);
    set_status_notice(app, &format!("Copied path: {path}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_157_tab_ops_helpers_bulk_indices_shortcuts_and_notices() {
        assert_eq!(indices_other_tabs(0, 0), Vec::<usize>::new());
        assert_eq!(indices_other_tabs(1, 0), Vec::<usize>::new());
        assert_eq!(indices_other_tabs(4, 2), vec![3, 1, 0]);
        assert_eq!(indices_other_tabs(4, 4), Vec::<usize>::new());

        assert_eq!(indices_tabs_to_right(0, 0), Vec::<usize>::new());
        assert_eq!(indices_tabs_to_right(3, 2), Vec::<usize>::new());
        assert_eq!(indices_tabs_to_right(3, 9), Vec::<usize>::new());
        assert_eq!(indices_tabs_to_right(5, usize::MAX), Vec::<usize>::new());
        assert_eq!(indices_tabs_to_right(5, 1), vec![4, 3, 2]);

        assert_eq!(
            resolve_tab_op_shortcut(b't' as c_uint, true, true, false),
            Some(LinuxTabShortcut::ReopenClosedTab)
        );
        assert_eq!(
            resolve_tab_op_shortcut(b'T' as c_uint, true, true, false),
            Some(LinuxTabShortcut::ReopenClosedTab)
        );
        assert_eq!(
            resolve_tab_op_shortcut(b'r' as c_uint, true, false, true),
            Some(LinuxTabShortcut::ToggleReadOnly)
        );
        assert_eq!(
            resolve_tab_op_shortcut(b'R' as c_uint, true, false, true),
            Some(LinuxTabShortcut::ToggleReadOnly)
        );
        assert_eq!(
            resolve_tab_op_shortcut(b't' as c_uint, false, true, false),
            None
        );
        assert_eq!(resolve_tab_op_shortcut(0x110000, true, true, false), None);

        assert_eq!(format_bulk_close_notice(0, 0), "No tabs to close.");
        assert_eq!(
            format_bulk_close_notice(0, 2),
            "Skipped 2 unsaved tab(s) — save or close individually."
        );
        assert_eq!(format_bulk_close_notice(3, 0), "Closed 3 tab(s).");
        assert_eq!(
            format_bulk_close_notice(2, 1),
            "Closed 2 tab(s); skipped 1 unsaved tab(s)."
        );

        assert_eq!(
            format_reopen_restored_notice("notes.md", false),
            "Reopened closed tab: notes.md"
        );
        assert_eq!(
            format_reopen_restored_notice("notes.md", true),
            "Reopened closed tab: notes.md (file missing on disk; restored unsaved snapshot)"
        );
    }
}
