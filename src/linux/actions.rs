//! Linux GTK 3 keyboard shortcuts, unsaved-changes close prompt, and tab closing.
use std::ffi::{c_int, c_uint};

use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::find_in_files::is_tab_unsaved;
use notezero::core::settings::{step_zoom, ReaderMode, ThemeMode};

use crate::linux::find_bar::find_in_active;
use crate::linux::gtk_ffi::{
    cstr, GPointer, GDK_CONTROL_MASK, GDK_MOD1_MASK, GDK_SHIFT_MASK, GTK_FILE_CHOOSER_ACTION_OPEN,
    GTK_RESPONSE_CANCEL, GTK_RESPONSE_NO, GTK_RESPONSE_YES, GTK_WRAP_NONE, GTK_WRAP_WORD,
};
use crate::linux::reader_interactive::{redo_active_tab, undo_active_tab};
use crate::linux::{json_fmt_gtk, session_io, tab_ops_gtk, LinuxApp};

const GDK_KEY_ESCAPE: c_uint = 0xff1b;
const GDK_KEY_TAB: c_uint = 0xff09;
const GDK_KEY_ISO_LEFT_TAB: c_uint = 0xfe20;
const GDK_KEY_PAGE_UP: c_uint = 0xff55;
const GDK_KEY_PAGE_DOWN: c_uint = 0xff56;
const GDK_KEY_RETURN: c_uint = 0xff0d;
const GDK_KEY_KP_ENTER: c_uint = 0xff8d;
const GDK_KEY_F2: c_uint = 0xffbf;
const GDK_KEY_F5: c_uint = 0xffc2;
const GDK_KEY_F7: c_uint = 0xffc4;
const GDK_KEY_F11: c_uint = 0xffc8;
/// Converts a Unicode scalar (`char`) offset into a UTF-8 byte offset in `text`.
pub(crate) fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
}
/// Converts a UTF-8 byte offset (clamped to a valid char boundary) into a `char` offset.
pub(crate) fn byte_to_char(text: &str, byte_idx: usize) -> usize {
    let mut clamped = byte_idx.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    text[..clamped].chars().count()
}
/// Cycles the Linux theme across Dark -> Light -> Paper and refreshes CSS + status.
pub(crate) unsafe fn cycle_theme(app: &mut LinuxApp) {
    app.theme = match app.theme {
        ThemeMode::Dark => ThemeMode::Light,
        ThemeMode::Light | ThemeMode::System => ThemeMode::Paper,
        ThemeMode::Paper => ThemeMode::Dark,
    };
    app.theme_overridden = false;
    app.apply_theme();
    crate::linux::settings_io_gtk::persist_settings(app);
}
/// Switches to the next (`delta = 1`) or previous (`delta = -1`) tab with wrap-around.
pub(crate) unsafe fn cycle_tab(app: &mut LinuxApp, delta: isize) {
    let cur = app.active_index().unwrap_or(0);
    let Some(next) = tab_ops_gtk::next_tab_index(cur, delta, app.tabs.len()) else {
        return;
    };
    (app.gtk.gtk_notebook_set_current_page)(app.notebook, next as c_int);
    app.refresh_reader_and_status(next);
    tab_ops_gtk::focus_tab_pane(app, next);
}
/// Toggles word wrap (`Alt+Z`) across all open source views.
pub(crate) unsafe fn toggle_word_wrap(app: &mut LinuxApp) {
    app.word_wrap = !app.word_wrap;
    let mode = if app.word_wrap {
        GTK_WRAP_WORD
    } else {
        GTK_WRAP_NONE
    };
    for t in &app.tabs {
        (app.gtk.gtk_text_view_set_wrap_mode)(t.src_view, mode);
    }
    let msg = cstr(if app.word_wrap {
        "Word Wrap: ON"
    } else {
        "Word Wrap: OFF"
    });
    (app.gtk.gtk_label_set_text)(app.status_label, msg.as_ptr());
    crate::linux::settings_io_gtk::persist_settings(app);
}
/// Shows a non-variadic Save / Discard / Cancel dialog for unsaved changes.
pub(crate) unsafe fn prompt_unsaved_changes(app: &LinuxApp, message: &str) -> c_int {
    let dlg = (app.gtk.gtk_dialog_new)();
    (app.gtk.gtk_window_set_title)(dlg, cstr("Unsaved Changes — NoteZero").as_ptr());
    let area = (app.gtk.gtk_dialog_get_content_area)(dlg);
    let lbl = (app.gtk.gtk_label_new)(cstr(message).as_ptr());
    (app.gtk.gtk_box_pack_start)(area, lbl, 1, 1, 14);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Cancel").as_ptr(), GTK_RESPONSE_CANCEL);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Discard").as_ptr(), GTK_RESPONSE_NO);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Save").as_ptr(), GTK_RESPONSE_YES);
    (app.gtk.gtk_widget_show_all)(dlg);
    let resp = (app.gtk.gtk_dialog_run)(dlg);
    (app.gtk.gtk_widget_destroy)(dlg);
    resp
}

/// Explicit allow-listed outcome for `prompt_unsaved_changes` (#159).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnsavedCloseDecision {
    SaveAndClose,
    DiscardAndClose,
    Cancel,
}

/// Allow-lists `GTK_RESPONSE_YES` / `GTK_RESPONSE_NO`; Escape/`X` (`-4`) or others cancel (#159).
pub(crate) fn decide_unsaved_close(resp: c_int) -> UnsavedCloseDecision {
    match resp {
        GTK_RESPONSE_YES => UnsavedCloseDecision::SaveAndClose,
        GTK_RESPONSE_NO => UnsavedCloseDecision::DiscardAndClose,
        _ => UnsavedCloseDecision::Cancel,
    }
}

/// Closes the active tab, prompting to save if it has unsaved edits.
pub(crate) unsafe fn close_active_tab(app: &mut LinuxApp) {
    let Some(mut idx) = app.active_index() else {
        return;
    };
    let target_view = app.tabs[idx].src_view;
    if is_tab_unsaved(app.tabs[idx].dirty, app.tabs[idx].meta_dirty, false) {
        let title = app.tabs[idx].title.clone();
        let resp =
            prompt_unsaved_changes(app, &format!("Save changes to \"{title}\" before closing?"));
        let Some(still_idx) = app.tabs.iter().position(|t| t.src_view == target_view) else {
            return;
        };
        idx = still_idx;
        match decide_unsaved_close(resp) {
            UnsavedCloseDecision::Cancel => return,
            UnsavedCloseDecision::SaveAndClose => {
                if app.active_index() != Some(idx) {
                    (app.gtk.gtk_notebook_set_current_page)(app.notebook, idx as c_int);
                }
                app.save_active(false);
                let Some(post_idx) = app.tabs.iter().position(|t| t.src_view == target_view) else {
                    return;
                };
                if is_tab_unsaved(
                    app.tabs[post_idx].dirty,
                    app.tabs[post_idx].meta_dirty,
                    false,
                ) {
                    return;
                }
                idx = post_idx;
            }
            UnsavedCloseDecision::DiscardAndClose => {}
        }
    }
    crate::linux::tab_ops_gtk::record_closed_tab(app, idx);
    crate::linux::large_file_gtk::release_and_remove_tab(app, idx);
    crate::linux::watch_and_compare_gtk::on_tab_closed(app, idx);
    app.last_find_char_offset = None;
    if app.tabs.is_empty() {
        crate::linux::status_inspector_gtk::clear_transient_status_notice(app, 0);
        app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
    } else if let Some(next_idx) = app.active_index() {
        crate::linux::status_inspector_gtk::clear_transient_status_notice(app, next_idx);
        app.refresh_reader_and_status(next_idx);
    }
    if let Some(active_idx) = app.active_index() {
        tab_ops_gtk::focus_tab_pane(app, active_idx);
        tab_ops_gtk::schedule_focus_active_tab(app);
    }
}

/// Handles `delete-event` on the main window so unsaved buffers are never silently discarded
/// and the `NZS1` session journal is persisted before exiting.
pub(crate) unsafe extern "C" fn on_delete_event(
    _w: GPointer,
    _ev: GPointer,
    data: GPointer,
) -> c_int {
    let app = &mut *(data as *mut LinuxApp);
    let prompt_indices = crate::linux::settings_io_gtk::collect_exit_prompt_indices(app);
    if prompt_indices.is_empty() {
        session_io::save_session_journal(app);
        return 0;
    }
    let prompt_views: Vec<GPointer> = prompt_indices
        .iter()
        .map(|&i| app.tabs[i].src_view)
        .collect();
    let msg = format!(
        "You have {} unsaved tab(s). Save before exiting?",
        prompt_views.len()
    );
    let resp = prompt_unsaved_changes(app, &msg);
    match decide_unsaved_close(resp) {
        UnsavedCloseDecision::DiscardAndClose => {
            for view in prompt_views {
                if let Some(tab) = app.tabs.iter_mut().find(|t| t.src_view == view) {
                    tab.clear_dirty();
                    if tab.path.is_none() {
                        let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
                        let _suppress = crate::linux::gtk_ffi::SuppressChangeGuard::enter();
                        app.gtk.write_buffer(src_buf, "");
                    }
                }
            }
            session_io::save_session_journal(app);
            0
        }
        UnsavedCloseDecision::SaveAndClose => {
            for view in prompt_views {
                let Some(i) = app.tabs.iter().position(|t| {
                    t.src_view == view && is_tab_unsaved(t.dirty, t.meta_dirty, false)
                }) else {
                    continue;
                };
                (app.gtk.gtk_notebook_set_current_page)(app.notebook, i as c_int);
                app.save_active(false);
                if app
                    .tabs
                    .iter()
                    .any(|t| t.src_view == view && is_tab_unsaved(t.dirty, t.meta_dirty, false))
                {
                    return 1;
                }
            }
            session_io::save_session_journal(app);
            0
        }
        UnsavedCloseDecision::Cancel => 1,
    }
}

/// Handles window-level keyboard shortcuts (`Ctrl+S/Shift+S/O/N/W/F/Q/1/2/3`, `Esc`, `F11`).
pub(crate) unsafe extern "C" fn on_key_press(_w: GPointer, ev: GPointer, data: GPointer) -> c_int {
    let app = &mut *(data as *mut LinuxApp);
    let mut keyval: c_uint = 0;
    let mut state: c_uint = 0;
    (app.gtk.gdk_event_get_keyval)(ev, &mut keyval);
    (app.gtk.gdk_event_get_state)(ev, &mut state);
    let ctrl = (state & GDK_CONTROL_MASK) != 0;
    let shift = (state & GDK_SHIFT_MASK) != 0;
    let alt = (state & GDK_MOD1_MASK) != 0;

    if crate::linux::multicursor_gtk::handle_key_press(app, keyval, ctrl, shift, alt) {
        return 1;
    }
    if crate::linux::text_ops_gtk::handle_key_press(app, keyval, ctrl, shift, alt)
        || crate::linux::tab_ops_gtk::handle_key_press(app, keyval, ctrl, shift, alt)
        || crate::linux::bracket_task_gtk::handle_key_press(app, keyval, ctrl, shift, alt)
    {
        return 1;
    }
    if ctrl && shift && !alt && (keyval == b'[' as c_uint || keyval == b'{' as c_uint) {
        crate::linux::fold_gutter_gtk::toggle_fold_at_cursor(app);
        return 1;
    }
    if ctrl && shift && !alt && (keyval == b']' as c_uint || keyval == b'}' as c_uint) {
        crate::linux::fold_gutter_gtk::unfold_all_active(app);
        return 1;
    }

    if keyval == GDK_KEY_ESCAPE && !app.palette_state.is_null() {
        crate::linux::palette_gtk::close_command_palette(app);
        return 1;
    }
    if keyval == GDK_KEY_ESCAPE && (app.find_visible || app.replace_visible) {
        app.find_visible = false;
        app.replace_visible = false;
        (app.gtk.gtk_widget_set_visible)(app.find_bar.replace_row, 0);
        (app.gtk.gtk_widget_set_visible)(app.find_bar.find_box, 0);
        if let Some(idx) = app.active_index() {
            (app.gtk.gtk_widget_grab_focus)(app.tabs[idx].src_view);
        }
        return 1;
    }
    if keyval == GDK_KEY_ESCAPE && app.split_compare.is_active() {
        crate::linux::watch_and_compare_gtk::exit_split_compare(app);
        return 1;
    }
    if app.find_visible && shift && (keyval == GDK_KEY_RETURN || keyval == GDK_KEY_KP_ENTER) {
        find_in_active(app, false);
        return 1;
    }
    if keyval == GDK_KEY_F2 && !alt {
        if ctrl && !shift {
            crate::linux::outline_and_bookmarks_gtk::toggle_bookmark_active(app);
            return 1;
        }
        if !ctrl {
            crate::linux::outline_and_bookmarks_gtk::navigate_bookmark_active(app, !shift);
            return 1;
        }
    }
    if keyval == 0xffc0 && !ctrl && !alt {
        crate::linux::find_bar::find_next_or_open(app, !shift);
        return 1;
    }
    if keyval == GDK_KEY_F5 && !ctrl && !alt && !shift {
        crate::linux::workflow_ops_gtk::insert_time_date_active(app);
        return 1;
    }
    if keyval == GDK_KEY_F7 && !ctrl && !alt && !shift {
        crate::linux::spellcheck_gtk::run_spellcheck_active_tab(app);
        return 1;
    }
    const GDK_KEY_F8: c_uint = 0xffc5;
    const GDK_KEY_F9: c_uint = 0xffc6;
    if keyval == GDK_KEY_F8 && !ctrl && !alt && !shift {
        crate::linux::focus_and_goto_gtk::toggle_focus_mode(app);
        return 1;
    }
    if keyval == GDK_KEY_F9 && !ctrl && !alt && !shift {
        crate::linux::focus_and_goto_gtk::toggle_typewriter_mode(app);
        return 1;
    }
    if keyval == GDK_KEY_F11 {
        let next = match app.mode {
            ReaderMode::Split => ReaderMode::Reader,
            ReaderMode::Reader => ReaderMode::Source,
            ReaderMode::Source => ReaderMode::Split,
        };
        crate::linux::settings_io_gtk::apply_user_mode(app, next);
        return 1;
    }
    if alt && !ctrl {
        if keyval == GDK_KEY_F7 {
            crate::linux::watch_and_compare_gtk::navigate_diff_hunk(app, !shift);
            return 1;
        }
        if char::from_u32(keyval).map(|c| c.to_ascii_lowercase()) == Some('z') {
            toggle_word_wrap(app);
            return 1;
        }
        return 0;
    }
    if !ctrl {
        return 0;
    }
    if keyval == GDK_KEY_TAB || keyval == GDK_KEY_ISO_LEFT_TAB {
        cycle_tab(
            app,
            if shift || keyval == GDK_KEY_ISO_LEFT_TAB {
                -1
            } else {
                1
            },
        );
        return 1;
    }
    if keyval == GDK_KEY_PAGE_DOWN {
        cycle_tab(app, 1);
        return 1;
    }
    if keyval == GDK_KEY_PAGE_UP {
        cycle_tab(app, -1);
        return 1;
    }
    let ch = char::from_u32(keyval).map(|c| c.to_ascii_lowercase());
    match ch {
        Some('=') | Some('+') => {
            crate::linux::settings_io_gtk::apply_user_zoom(app, step_zoom(app.zoom_pct, 10));
            1
        }
        Some('-') | Some('_') => {
            crate::linux::settings_io_gtk::apply_user_zoom(app, step_zoom(app.zoom_pct, -10));
            1
        }
        Some('0') if alt && !shift => {
            crate::linux::workflow_ops_gtk::fold_all_active(app);
            1
        }
        Some('0') => {
            crate::linux::settings_io_gtk::apply_user_zoom(app, 100);
            1
        }
        Some('z') if !shift => {
            undo_active_tab(app);
            1
        }
        Some('y') | Some('z') => {
            redo_active_tab(app);
            1
        }
        Some('d') if alt && !shift => {
            crate::linux::watch_and_compare_gtk::toggle_split_compare(app);
            1
        }
        Some('c') if alt && !shift => {
            crate::linux::watch_and_compare_gtk::toggle_clone_view(app);
            1
        }
        Some('e') if alt && !shift => {
            crate::linux::export_ui::export_active_tab(
                app,
                crate::linux::export_ui::ExportKind::Pdf,
            );
            1
        }
        Some('e') if !alt && !shift => {
            crate::linux::export_ui::export_active_tab(
                app,
                crate::linux::export_ui::ExportKind::Html,
            );
            1
        }
        Some('s') if alt && !shift => {
            crate::linux::workflow_ops_gtk::save_all_tabs(app);
            1
        }
        Some('s') => {
            app.save_active(shift);
            1
        }
        Some('k') if shift && !alt => {
            crate::linux::agent_tools_gtk::clean_ai_output_active(app);
            1
        }
        Some('k') if !shift && !alt => {
            crate::linux::palette_gtk::open_command_palette(app);
            1
        }
        Some('v') if shift && !alt => {
            crate::linux::agent_tools_gtk::paste_clean_active(app);
            1
        }
        Some('p') if !shift && !alt => {
            crate::linux::print_gtk::print_active_tab(app);
            1
        }
        Some('p') if shift && !alt => {
            crate::linux::palette_gtk::open_command_palette(app);
            1
        }
        Some('p') if alt && !shift => {
            crate::linux::macros_gtk::playback_macro_active(app);
            1
        }
        Some('r') if shift && !alt => {
            crate::linux::macros_gtk::toggle_macro_recording_active(app);
            1
        }
        Some('j') if shift && !alt => {
            json_fmt_gtk::run_json_action_active(app, json_fmt_gtk::JsonTransformKind::Pretty);
            1
        }
        Some('b') if !shift && !alt => {
            crate::linux::workspace_tree_gtk::toggle_workspace_tree(app);
            1
        }
        Some('o') if alt && !shift => {
            crate::linux::workspace_tree_gtk::open_quick_open_dialog(app);
            1
        }
        Some('o') if shift && !alt => {
            crate::linux::outline_and_bookmarks_gtk::toggle_outline(app);
            1
        }
        Some('o') if !alt => {
            if let Some(p) = app.choose_file(GTK_FILE_CHOOSER_ACTION_OPEN, "Open File") {
                app.open_path(&p);
            }
            1
        }
        Some('n') if shift && !alt => {
            crate::linux::window_and_tail_gtk::open_new_window(app);
            1
        }
        Some('n') => {
            app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
            1
        }
        Some('w') => {
            close_active_tab(app);
            1
        }
        Some('f') if shift => {
            crate::linux::find_in_files_dialog::open_dialog(app);
            1
        }
        Some('f') => {
            open_find_bar(app, false);
            1
        }
        Some('g') if !shift && !alt => {
            crate::linux::focus_and_goto_gtk::open_goto_line_dialog(app);
            1
        }
        Some('h') => {
            open_find_bar(app, true);
            1
        }
        Some('q') => {
            if on_delete_event(std::ptr::null_mut(), std::ptr::null_mut(), data) == 0 {
                (app.gtk.gtk_main_quit)();
            }
            1
        }
        Some('1') => {
            crate::linux::settings_io_gtk::apply_user_mode(app, ReaderMode::Reader);
            1
        }
        Some('2') => {
            crate::linux::settings_io_gtk::apply_user_mode(app, ReaderMode::Split);
            1
        }
        Some('3') => {
            crate::linux::settings_io_gtk::apply_user_mode(app, ReaderMode::Source);
            1
        }
        _ => 0,
    }
}

/// Shows the inline Find (or Find & Replace) bar and focuses the search input.
pub(crate) unsafe fn open_find_bar(app: &mut LinuxApp, show_replace: bool) {
    app.find_visible = true;
    app.replace_visible = show_replace;
    (app.gtk.gtk_widget_set_visible)(app.find_bar.find_box, 1);
    (app.gtk.gtk_widget_set_visible)(app.find_bar.replace_row, c_int::from(show_replace));
    (app.gtk.gtk_widget_grab_focus)(app.find_bar.find_entry);
}

pub(crate) unsafe extern "C" fn on_new_tab(_w: GPointer, data: GPointer) {
    (&mut *(data as *mut LinuxApp)).add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
}
pub(crate) unsafe extern "C" fn on_close_tab(_w: GPointer, data: GPointer) {
    close_active_tab(&mut *(data as *mut LinuxApp));
}
pub(crate) unsafe extern "C" fn on_open(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    if let Some(p) = app.choose_file(GTK_FILE_CHOOSER_ACTION_OPEN, "Open File") {
        app.open_path(&p);
    }
}
pub(crate) unsafe extern "C" fn on_save(_w: GPointer, data: GPointer) {
    (&mut *(data as *mut LinuxApp)).save_active(false);
}
pub(crate) unsafe extern "C" fn on_toggle_mode(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    let next = match app.mode {
        ReaderMode::Split => ReaderMode::Source,
        ReaderMode::Source => ReaderMode::Reader,
        ReaderMode::Reader => ReaderMode::Split,
    };
    crate::linux::settings_io_gtk::apply_user_mode(app, next);
}
pub(crate) unsafe extern "C" fn on_toggle_theme(_w: GPointer, data: GPointer) {
    cycle_theme(&mut *(data as *mut LinuxApp));
}

/// Returns `true` when startup keyboard focus should land on the source editor (`src_view`)
/// rather than the read-only Reader View (`rdr_view`).
pub(crate) fn startup_focus_uses_source(mode: ReaderMode) -> bool {
    !matches!(mode, ReaderMode::Reader)
}

/// Hides initially-closed sidebars and the Find Bar after `gtk_widget_show_all`, reapplies
/// active `ReaderMode` pane visibility, and focuses the active tab's editor (#153).
pub(crate) unsafe fn finalize_startup_window(app: &mut LinuxApp) {
    (app.gtk.gtk_widget_set_visible)(app.outline.container, 0);
    (app.gtk.gtk_widget_set_visible)(app.find_bar.replace_row, 0);
    (app.gtk.gtk_widget_set_visible)(app.find_bar.find_box, 0);
    app.apply_mode_to_all_tabs();
    if let Some(idx) = app
        .active_index()
        .or_else(|| (!app.tabs.is_empty()).then_some(0))
    {
        tab_ops_gtk::focus_tab_pane(app, idx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_153_startup_focus_prefers_source_unless_reader_only() {
        assert!(startup_focus_uses_source(ReaderMode::Split));
        assert!(startup_focus_uses_source(ReaderMode::Source));
        assert!(!startup_focus_uses_source(ReaderMode::Reader));
    }

    #[test]
    fn issue_159_unsaved_dialog_escape_and_delete_event_cancel() {
        use crate::linux::gtk_ffi::GTK_RESPONSE_DELETE_EVENT;
        use UnsavedCloseDecision as D;
        assert_eq!(decide_unsaved_close(GTK_RESPONSE_YES), D::SaveAndClose);
        assert_eq!(decide_unsaved_close(GTK_RESPONSE_NO), D::DiscardAndClose);
        for cancel in [
            GTK_RESPONSE_DELETE_EVENT,
            GTK_RESPONSE_CANCEL,
            -1,
            -7,
            -11,
            0,
            42,
        ] {
            assert_eq!(decide_unsaved_close(cancel), UnsavedCloseDecision::Cancel);
        }
    }
}
