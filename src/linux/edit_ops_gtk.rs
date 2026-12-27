//! Linux GTK 3 core Edit clipboard/selection commands (`Cut`, `Copy`, `Paste`,
//! `Delete Selection`) and `File: Open Settings File (settings.ini)` parity for
//! the Command Palette (`Rule 120`).

use std::ffi::{c_int, CStr};
use std::path::Path;

use notezero::core::encoding::compute_stats;
use notezero::core::settings::{ReaderMode, Settings};

use crate::linux::gtk_ffi::{sanitize_for_gtk_utf8, GtkTextIter, SuppressChangeGuard};
use crate::linux::reader_interactive::{
    record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::{
    fold_gutter_gtk, large_file_gtk, search_badge_gtk, session_io, settings_io_gtk,
    source_highlight, LinuxApp,
};

/// Formats a concise status notice for a Cut, Copy, Paste, or Delete Selection action.
pub(crate) fn format_edit_op_notice(verb: &str, char_count: usize) -> String {
    let unit = if char_count == 1 { "char" } else { "chars" };
    format!("{verb} {char_count} {unit}")
}

/// Ensures `settings.ini` exists at `path` (creating it via atomic write with `settings`
/// when absent) without overwriting an existing user-edited file or following symlinks.
pub(crate) fn ensure_settings_file_for_open(
    path: &Path,
    settings: &Settings,
) -> std::io::Result<bool> {
    if std::fs::symlink_metadata(path).is_ok() {
        return Ok(false);
    }
    settings_io_gtk::save_settings_to_path(path, settings)?;
    Ok(true)
}

unsafe fn write_gtk_clipboard(app: &LinuxApp, text: &str) -> Result<(), &'static str> {
    let clean = text.replace('\0', " ");
    let len = c_int::try_from(clean.len()).map_err(|_| "Selection too large for clipboard.")?;
    let disp = (app.gtk.gdk_display_get_default)();
    let cb = if disp.is_null() {
        std::ptr::null_mut()
    } else {
        (app.gtk.gtk_clipboard_get_default)(disp)
    };
    if cb.is_null() {
        return Err("Clipboard unavailable.");
    }
    (app.gtk.gtk_clipboard_set_text)(cb, clean.as_ptr().cast(), len);
    Ok(())
}

unsafe fn read_selected_text(
    app: &LinuxApp,
    src_buf: crate::linux::gtk_ffi::GtkWidget,
) -> Option<(String, GtkTextIter, GtkTextIter)> {
    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    if (app.gtk.gtk_text_buffer_get_selection_bounds)(src_buf, &mut s_it, &mut e_it) == 0 {
        return None;
    }
    let raw = (app.gtk.gtk_text_buffer_get_text)(src_buf, &s_it, &e_it, 1);
    if raw.is_null() {
        return None;
    }
    let text = CStr::from_ptr(raw).to_string_lossy().into_owned();
    (app.gtk.g_free)(raw.cast());
    if text.is_empty() {
        None
    } else {
        Some((text, s_it, e_it))
    }
}

unsafe fn finalize_buffer_edit(app: &mut LinuxApp, idx: usize, old_text: &str, notice: &str) {
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }
    if app.tabs[idx].fold.collapsed_lines().is_empty()
        && large_file_gtk::try_handle_large_buffer_change(app, idx, src_buf)
    {
        set_status_notice(app, notice);
        return;
    }
    let edited_visible = app.gtk.read_buffer(src_buf);
    let reconciled = fold_gutter_gtk::reconcile_linux_edit(&mut app.tabs[idx], &edited_visible);
    fold_gutter_gtk::sync_reprojected_if_needed(app, idx, &edited_visible, &reconciled);
    let new_text = reconciled.full_text;
    app.tabs[idx].stats = compute_stats(&new_text);
    source_highlight::refresh_tab_syntax(app, idx);
    record_undo_transition(&mut app.tabs[idx], old_text, &new_text);
    app.last_find_char_offset = None;
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    if app.find_visible {
        search_badge_gtk::refresh_find_badge_for_tab(app, idx);
    }
    set_status_notice(app, notice);
}

/// Copies the current selection in the active tab to the GTK clipboard (`Ctrl+C`).
pub(crate) unsafe fn copy_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }
    let Some((selected, _, _)) = read_selected_text(app, src_buf) else {
        set_status_notice(app, "No selection to copy.");
        return;
    };
    let chars = selected.chars().count();
    match write_gtk_clipboard(app, &selected) {
        Ok(()) => set_status_notice(app, &format_edit_op_notice("Copied", chars)),
        Err(msg) => set_status_notice(app, msg),
    }
}

/// Cuts the current selection in the active tab to the GTK clipboard (`Ctrl+X`).
pub(crate) unsafe fn cut_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }
    let Some((selected, mut s_it, mut e_it)) = read_selected_text(app, src_buf) else {
        set_status_notice(app, "No selection to cut.");
        return;
    };
    if let Err(msg) = write_gtk_clipboard(app, &selected) {
        set_status_notice(app, msg);
        return;
    }
    let chars = selected.chars().count();
    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    {
        let _suppress = SuppressChangeGuard::enter();
        (app.gtk.gtk_text_buffer_begin_user_action)(src_buf);
        (app.gtk.gtk_text_buffer_delete)(src_buf, &mut s_it, &mut e_it);
        (app.gtk.gtk_text_buffer_end_user_action)(src_buf);
    }
    finalize_buffer_edit(app, idx, &old_text, &format_edit_op_notice("Cut", chars));
}

/// Deletes the current selection in the active tab without touching the clipboard (`Del`).
pub(crate) unsafe fn delete_selection_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }
    let Some((selected, mut s_it, mut e_it)) = read_selected_text(app, src_buf) else {
        set_status_notice(app, "No selection to delete.");
        return;
    };
    let chars = selected.chars().count();
    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    {
        let _suppress = SuppressChangeGuard::enter();
        (app.gtk.gtk_text_buffer_begin_user_action)(src_buf);
        (app.gtk.gtk_text_buffer_delete)(src_buf, &mut s_it, &mut e_it);
        (app.gtk.gtk_text_buffer_end_user_action)(src_buf);
    }
    finalize_buffer_edit(
        app,
        idx,
        &old_text,
        &format_edit_op_notice("Deleted", chars),
    );
}

/// Pastes text from the GTK clipboard at the caret or replaces the selection (`Ctrl+V`).
pub(crate) unsafe fn paste_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let clip = fold_gutter_gtk::read_gtk_clipboard(app);
    // Re-validate active tab & read-only after `gtk_clipboard_wait_for_text`'s nested loop.
    let Some(idx) = app.active_index() else {
        return;
    };
    let Some(clip_text) = clip.filter(|s| !s.is_empty()) else {
        set_status_notice(app, "Clipboard is empty.");
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }
    let (safe, _) = sanitize_for_gtk_utf8(&clip_text);
    let Ok(safe_len) = c_int::try_from(safe.len()) else {
        set_status_notice(app, "Clipboard text too large to paste.");
        return;
    };
    let chars = safe.chars().count();
    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    {
        let _suppress = SuppressChangeGuard::enter();
        (app.gtk.gtk_text_buffer_begin_user_action)(src_buf);
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        if (app.gtk.gtk_text_buffer_get_selection_bounds)(src_buf, &mut s_it, &mut e_it) != 0 {
            (app.gtk.gtk_text_buffer_delete)(src_buf, &mut s_it, &mut e_it);
        }
        let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
        if !mark.is_null() {
            let mut ins = GtkTextIter::zeroed();
            (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut ins, mark);
            (app.gtk.gtk_text_buffer_insert)(src_buf, &mut ins, safe.as_ptr().cast(), safe_len);
        }
        (app.gtk.gtk_text_buffer_end_user_action)(src_buf);
    }
    finalize_buffer_edit(app, idx, &old_text, &format_edit_op_notice("Pasted", chars));
}

/// Opens the persistent Linux `settings.ini` file in a tab (creating it if absent).
pub(crate) unsafe fn open_settings_file_active(app: &mut LinuxApp) {
    let Some(path) = settings_io_gtk::settings_file_path() else {
        set_status_notice(app, "Settings path unavailable.");
        return;
    };
    if let Err(err) = ensure_settings_file_for_open(&path, &app.settings) {
        set_status_notice(app, &format!("Could not initialize settings.ini: {err}"));
        return;
    }
    let Some(path_str) = path.to_str() else {
        set_status_notice(app, "Settings path is not valid UTF-8.");
        return;
    };
    app.status_notice = None;
    app.open_path(path_str);
    if app.mode == ReaderMode::Reader {
        app.mode = ReaderMode::Source;
        app.apply_mode_to_all_tabs();
    }
    if app.status_notice.is_none() {
        set_status_notice(app, &format!("Opened {path_str}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn linux_edit_ops_clipboard_and_settings_parity() {
        assert_eq!(format_edit_op_notice("Copied", 1), "Copied 1 char");
        assert_eq!(format_edit_op_notice("Cut", 12), "Cut 12 chars");
        assert_eq!(format_edit_op_notice("Pasted", 0), "Pasted 0 chars");
        assert_eq!(format_edit_op_notice("Deleted", 5), "Deleted 5 chars");

        let dir = std::env::temp_dir().join(format!("notezero_r120_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _guard = TempDirGuard(dir.clone());
        let path = dir.join("settings.ini");
        let cfg = settings_io_gtk::linux_default_settings();
        let created = ensure_settings_file_for_open(&path, &cfg).expect("create settings.ini");
        assert!(created);
        assert!(path.exists());
        let entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("read_dir")
            .filter_map(Result::ok)
            .collect();
        assert_eq!(
            entries.len(),
            1,
            "no leftover temp files after atomic write"
        );
        let first_body = std::fs::read_to_string(&path).expect("read settings.ini");
        assert!(first_body.contains("theme="));
        // Second call must NOT overwrite an existing user-edited settings.ini.
        std::fs::write(&path, "# custom\ntheme=Paper\n").expect("write custom");
        let created_again =
            ensure_settings_file_for_open(&path, &cfg).expect("existing settings.ini");
        assert!(!created_again);
        assert_eq!(
            std::fs::read_to_string(&path).expect("read custom"),
            "# custom\ntheme=Paper\n"
        );
        // Invalid parent path (file used as directory) must fail cleanly.
        assert!(ensure_settings_file_for_open(&path.join("nested.ini"), &cfg).is_err());
    }
}
