//! Linux GTK 3 keyboard shortcuts, Find+Replace bar, unsaved-changes close prompt, and tab closing.

use std::ffi::{c_int, c_uint, CStr};

use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::search::SearchOptions;
use notezero::core::settings::{step_zoom, ReaderMode, ThemeMode};

use crate::linux::gtk_ffi::{
    cstr, GPointer, GtkLib, GtkTextIter, GtkWidget, GDK_CONTROL_MASK, GDK_MOD1_MASK,
    GDK_SHIFT_MASK, GTK_FILE_CHOOSER_ACTION_OPEN, GTK_ORIENTATION_HORIZONTAL,
    GTK_ORIENTATION_VERTICAL, GTK_RESPONSE_CANCEL, GTK_RESPONSE_NO, GTK_RESPONSE_YES,
    GTK_WRAP_NONE, GTK_WRAP_WORD,
};
use crate::linux::reader_interactive::{
    guarded_replace_all, guarded_replace_first, record_undo_transition, redo_active_tab,
    reject_if_read_only, set_status_notice, undo_active_tab,
};
use crate::linux::{session_io, LinuxApp};

const GDK_KEY_ESCAPE: c_uint = 0xff1b;
const GDK_KEY_TAB: c_uint = 0xff09;
const GDK_KEY_ISO_LEFT_TAB: c_uint = 0xfe20;
const GDK_KEY_PAGE_UP: c_uint = 0xff55;
const GDK_KEY_PAGE_DOWN: c_uint = 0xff56;
const GDK_KEY_RETURN: c_uint = 0xff0d;
const GDK_KEY_KP_ENTER: c_uint = 0xff8d;
const GDK_KEY_F11: c_uint = 0xffc8;

/// Widgets composing the collapsible Linux Find + Replace bar.
pub(crate) struct FindBarWidgets {
    pub(crate) find_box: GtkWidget,
    pub(crate) find_entry: GtkWidget,
    pub(crate) find_next_btn: GtkWidget,
    pub(crate) replace_row: GtkWidget,
    pub(crate) replace_entry: GtkWidget,
    pub(crate) replace_btn: GtkWidget,
    pub(crate) replace_all_btn: GtkWidget,
}

/// Builds the 2-row Find + Replace bar (`Ctrl+F` / `Ctrl+H`) packed at the top of `root_box`.
pub(crate) unsafe fn build_find_bar(gtk: &GtkLib, root_box: GtkWidget) -> FindBarWidgets {
    let find_box = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 4);

    let find_row = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let find_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(find_entry, "Find");
    (gtk.gtk_entry_set_placeholder_text)(
        find_entry,
        cstr("Find in document (Enter / Shift+Enter)…").as_ptr(),
    );
    let find_next_btn = (gtk.gtk_button_new_with_label)(cstr("Find Next").as_ptr());
    (gtk.gtk_box_pack_start)(find_row, find_entry, 1, 1, 6);
    (gtk.gtk_box_pack_start)(find_row, find_next_btn, 0, 0, 4);
    (gtk.gtk_box_pack_start)(find_box, find_row, 0, 0, 2);

    let replace_row = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let replace_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(replace_entry, "Replace");
    (gtk.gtk_entry_set_placeholder_text)(replace_entry, cstr("Replace with…").as_ptr());
    let replace_btn = (gtk.gtk_button_new_with_label)(cstr("Replace").as_ptr());
    let replace_all_btn = (gtk.gtk_button_new_with_label)(cstr("Replace All").as_ptr());
    (gtk.gtk_box_pack_start)(replace_row, replace_entry, 1, 1, 6);
    (gtk.gtk_box_pack_start)(replace_row, replace_btn, 0, 0, 2);
    (gtk.gtk_box_pack_start)(replace_row, replace_all_btn, 0, 0, 4);
    (gtk.gtk_box_pack_start)(find_box, replace_row, 0, 0, 2);

    (gtk.gtk_box_pack_start)(root_box, find_box, 0, 0, 4);
    FindBarWidgets {
        find_box,
        find_entry,
        find_next_btn,
        replace_row,
        replace_entry,
        replace_btn,
        replace_all_btn,
    }
}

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
    app.apply_theme();
}

/// Switches to the next (`delta = 1`) or previous (`delta = -1`) tab with wrap-around.
pub(crate) unsafe fn cycle_tab(app: &mut LinuxApp, delta: isize) {
    let count = app.tabs.len();
    if count <= 1 {
        return;
    }
    let cur = app.active_index().unwrap_or(0) as isize;
    let next = (cur + delta).rem_euclid(count as isize);
    (app.gtk.gtk_notebook_set_current_page)(app.notebook, next as c_int);
    app.refresh_reader_and_status(next as usize);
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

/// Closes the active tab, prompting to save if it has unsaved edits.
pub(crate) unsafe fn close_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if app.tabs[idx].dirty {
        let title = app.tabs[idx].title.clone();
        let resp =
            prompt_unsaved_changes(app, &format!("Save changes to \"{title}\" before closing?"));
        if resp == GTK_RESPONSE_CANCEL || resp < -10 {
            return;
        }
        if resp == GTK_RESPONSE_YES {
            app.save_active(false);
            if app.tabs.get(idx).is_some_and(|t| t.dirty) {
                return;
            }
        }
    }
    (app.gtk.gtk_notebook_remove_page)(app.notebook, idx as c_int);
    app.tabs.remove(idx);
    if app.tabs.is_empty() {
        app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
    } else if let Some(next_idx) = app.active_index() {
        app.refresh_reader_and_status(next_idx);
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
    let dirty_count = app.tabs.iter().filter(|t| t.dirty).count();
    if dirty_count == 0 {
        session_io::save_session_journal(app);
        return 0;
    }
    let resp = prompt_unsaved_changes(
        app,
        &format!("You have {dirty_count} unsaved tab(s). Save before exiting?"),
    );
    if resp == GTK_RESPONSE_NO {
        for tab in &mut app.tabs {
            tab.dirty = false;
            if tab.path.is_none() {
                let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
                app.suppress_change = true;
                app.gtk.write_buffer(src_buf, "");
                app.suppress_change = false;
            }
        }
        session_io::save_session_journal(app);
        return 0;
    }
    if resp == GTK_RESPONSE_YES {
        for i in 0..app.tabs.len() {
            if app.tabs[i].dirty {
                (app.gtk.gtk_notebook_set_current_page)(app.notebook, i as c_int);
                app.save_active(false);
                if app.tabs[i].dirty {
                    return 1;
                }
            }
        }
        session_io::save_session_journal(app);
        return 0;
    }
    1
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

    if keyval == GDK_KEY_ESCAPE && (app.find_visible || app.replace_visible) {
        app.find_visible = false;
        app.replace_visible = false;
        (app.gtk.gtk_widget_set_visible)(app.replace_row, 0);
        (app.gtk.gtk_widget_set_visible)(app.find_box, 0);
        if let Some(idx) = app.active_index() {
            (app.gtk.gtk_widget_grab_focus)(app.tabs[idx].src_view);
        }
        return 1;
    }
    if app.find_visible && shift && (keyval == GDK_KEY_RETURN || keyval == GDK_KEY_KP_ENTER) {
        find_in_active(app, false);
        return 1;
    }
    if keyval == GDK_KEY_F11 {
        app.mode = match app.mode {
            ReaderMode::Split => ReaderMode::Reader,
            ReaderMode::Reader => ReaderMode::Source,
            ReaderMode::Source => ReaderMode::Split,
        };
        app.apply_mode_to_all_tabs();
        return 1;
    }
    if alt && !ctrl {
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
            app.zoom_pct = step_zoom(app.zoom_pct, 10);
            app.apply_theme();
            1
        }
        Some('-') | Some('_') => {
            app.zoom_pct = step_zoom(app.zoom_pct, -10);
            app.apply_theme();
            1
        }
        Some('0') => {
            app.zoom_pct = 100;
            app.apply_theme();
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
        Some('s') => {
            app.save_active(shift);
            1
        }
        Some('o') => {
            if let Some(p) = app.choose_file(GTK_FILE_CHOOSER_ACTION_OPEN, "Open File") {
                app.open_path(&p);
            }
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
            app.find_visible = true;
            app.replace_visible = false;
            (app.gtk.gtk_widget_set_visible)(app.find_box, 1);
            (app.gtk.gtk_widget_set_visible)(app.replace_row, 0);
            (app.gtk.gtk_widget_grab_focus)(app.find_entry);
            1
        }
        Some('h') => {
            app.find_visible = true;
            app.replace_visible = true;
            (app.gtk.gtk_widget_set_visible)(app.find_box, 1);
            (app.gtk.gtk_widget_set_visible)(app.replace_row, 1);
            (app.gtk.gtk_widget_grab_focus)(app.find_entry);
            1
        }
        Some('q') => {
            if on_delete_event(std::ptr::null_mut(), std::ptr::null_mut(), data) == 0 {
                (app.gtk.gtk_main_quit)();
            }
            1
        }
        Some('1') => {
            app.mode = ReaderMode::Reader;
            app.apply_mode_to_all_tabs();
            1
        }
        Some('2') => {
            app.mode = ReaderMode::Split;
            app.apply_mode_to_all_tabs();
            1
        }
        Some('3') => {
            app.mode = ReaderMode::Source;
            app.apply_mode_to_all_tabs();
            1
        }
        _ => 0,
    }
}

/// Finds, selects, and scrolls to the next (`forward = true`) or previous (`forward = false`)
/// match in the active tab's source view.
pub(crate) unsafe fn find_in_active(app: &mut LinuxApp, forward: bool) {
    let query = read_entry_text(app, app.find_entry);
    let Some(idx) = app.active_index() else {
        return;
    };
    let src_view = app.tabs[idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let text = app.gtk.read_buffer(src_buf);
    if query.is_empty() {
        set_status_notice(app, "Find: enter search text");
        return;
    }
    let matches: Vec<usize> = text
        .match_indices(&query)
        .map(|(byte_off, _)| text[..byte_off].chars().count())
        .collect();
    if matches.is_empty() {
        set_status_notice(app, &format!("Find '{query}': 0 matches"));
        return;
    }
    let next_pos = if forward {
        matches
            .iter()
            .position(|&off| off > app.last_find_char_offset)
            .unwrap_or(0)
    } else {
        matches
            .iter()
            .rposition(|&off| off < app.last_find_char_offset)
            .unwrap_or(matches.len() - 1)
    };
    let char_start = matches[next_pos];
    let char_end = char_start + query.chars().count();
    app.last_find_char_offset = char_start;

    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut s_it, char_start as c_int);
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut e_it, char_end as c_int);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &s_it, &e_it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut s_it, 0.15, 0, 0.0, 0.5);

    set_status_notice(
        app,
        &format!("Find '{query}': match {}/{}", next_pos + 1, matches.len()),
    );
}

unsafe fn read_entry_text(app: &LinuxApp, entry: GtkWidget) -> String {
    let raw = (app.gtk.gtk_entry_get_text)(entry);
    if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    }
}

/// Replaces the next match at or after the active selection/caret in the current Linux tab.
pub(crate) unsafe fn replace_next_in_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let query = read_entry_text(app, app.find_entry);
    if query.is_empty() {
        set_status_notice(app, "Replace: enter search text");
        return;
    }
    let replacement = read_entry_text(app, app.replace_entry);
    let src_view = app.tabs[idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let text = app.gtk.read_buffer(src_buf);

    let mut sel_start = GtkTextIter::zeroed();
    let mut sel_end = GtkTextIter::zeroed();
    let start_char =
        if (app.gtk.gtk_text_buffer_get_selection_bounds)(src_buf, &mut sel_start, &mut sel_end)
            != 0
        {
            (app.gtk.gtk_text_iter_get_offset)(&sel_start).max(0) as usize
        } else {
            let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
            (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut sel_start, mark);
            (app.gtk.gtk_text_iter_get_offset)(&sel_start).max(0) as usize
        };
    let from_byte = char_to_byte(&text, start_char);
    let opts = SearchOptions {
        case_sensitive: true,
        whole_word: false,
        wrap_around: true,
    };
    let Ok(Some((updated, next_byte))) = guarded_replace_first(
        app.tabs[idx].read_only,
        &text,
        &query,
        &replacement,
        from_byte,
        opts,
    ) else {
        set_status_notice(app, &format!("Replace '{query}': 0 matches"));
        return;
    };

    app.suppress_change = true;
    app.gtk.write_buffer(src_buf, &updated);
    app.suppress_change = false;
    record_undo_transition(&mut app.tabs[idx], &text, &updated);
    app.tabs[idx].dirty = true;
    let next_char = byte_to_char(&updated, next_byte);
    app.last_find_char_offset = next_char;
    let mut it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut it, next_char as c_int);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &it, &it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut it, 0.15, 0, 0.0, 0.5);
    app.refresh_reader_and_status(idx);
    set_status_notice(app, &format!("Replaced 1 occurrence of '{query}'"));
}

/// Replaces every occurrence of the Find query with the Replace text in the current Linux tab.
pub(crate) unsafe fn replace_all_in_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let query = read_entry_text(app, app.find_entry);
    if query.is_empty() {
        set_status_notice(app, "Replace All: enter search text");
        return;
    }
    let replacement = read_entry_text(app, app.replace_entry);
    let src_view = app.tabs[idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let text = app.gtk.read_buffer(src_buf);
    let opts = SearchOptions {
        case_sensitive: true,
        whole_word: false,
        wrap_around: true,
    };
    let Ok((updated, count)) =
        guarded_replace_all(app.tabs[idx].read_only, &text, &query, &replacement, opts)
    else {
        return;
    };
    if count == 0 {
        set_status_notice(app, &format!("Replace All '{query}': 0 matches"));
        return;
    }

    app.suppress_change = true;
    app.gtk.write_buffer(src_buf, &updated);
    app.suppress_change = false;
    record_undo_transition(&mut app.tabs[idx], &text, &updated);
    app.tabs[idx].dirty = true;
    app.last_find_char_offset = 0;
    app.refresh_reader_and_status(idx);
    set_status_notice(app, &format!("Replaced {count} occurrence(s) of '{query}'"));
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
    app.mode = match app.mode {
        ReaderMode::Split => ReaderMode::Source,
        ReaderMode::Source => ReaderMode::Reader,
        ReaderMode::Reader => ReaderMode::Split,
    };
    app.apply_mode_to_all_tabs();
}

pub(crate) unsafe extern "C" fn on_toggle_theme(_w: GPointer, data: GPointer) {
    cycle_theme(&mut *(data as *mut LinuxApp));
}

pub(crate) unsafe extern "C" fn on_toggle_find(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.find_visible = !app.find_visible;
    (app.gtk.gtk_widget_set_visible)(app.find_box, i32::from(app.find_visible));
    if !app.find_visible {
        app.replace_visible = false;
        (app.gtk.gtk_widget_set_visible)(app.replace_row, 0);
    } else {
        (app.gtk.gtk_widget_set_visible)(app.replace_row, i32::from(app.replace_visible));
        (app.gtk.gtk_widget_grab_focus)(app.find_entry);
    }
}

pub(crate) unsafe extern "C" fn on_find_activate(_w: GPointer, data: GPointer) {
    find_in_active(&mut *(data as *mut LinuxApp), true);
}

pub(crate) unsafe extern "C" fn on_replace_next(_w: GPointer, data: GPointer) {
    replace_next_in_active(&mut *(data as *mut LinuxApp));
}

pub(crate) unsafe extern "C" fn on_replace_all(_w: GPointer, data: GPointer) {
    replace_all_in_active(&mut *(data as *mut LinuxApp));
}
