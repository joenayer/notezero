//! Linux GTK 3 Command Palette window lifecycle and core command execution helpers.

use std::ffi::c_int;

use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GTK_FILE_CHOOSER_ACTION_OPEN, GTK_ORIENTATION_VERTICAL,
    GTK_WINDOW_TOPLEVEL,
};
use crate::linux::{
    actions, bracket_task_gtk, disk_diff_gtk, edit_ops_gtk, encoding_eol_about_gtk, find_bar,
    font_accent_gtk, multicursor_gtk, reader_interactive, settings_io_gtk, view_chrome_gtk,
    watch_and_compare_gtk, window_and_tail_gtk, LinuxApp,
};

use super::{callbacks, populate_palette, LinuxCommandId as C, PaletteState};

pub(super) unsafe fn open_command_palette_impl(app: &mut LinuxApp) {
    if !app.palette_state.is_null() {
        let state = &*(app.palette_state as *const PaletteState);
        (app.gtk.gtk_window_present)(state.window);
        (app.gtk.gtk_widget_grab_focus)(state.entry);
        return;
    }
    let app_ptr: *mut LinuxApp = app;
    let gtk = &(*app_ptr).gtk;
    let window = (gtk.gtk_window_new)(GTK_WINDOW_TOPLEVEL);
    (gtk.gtk_window_set_title)(window, cstr("Command Palette — NoteZero").as_ptr());
    (gtk.gtk_window_set_default_size)(window, 560, 380);
    (gtk.gtk_window_set_transient_for)(window, (*app_ptr).window);
    (gtk.gtk_window_set_destroy_with_parent)(window, 1);
    let root = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 6);
    (gtk.gtk_container_add)(window, root);
    let entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(entry, "Command Palette Search");
    (gtk.gtk_entry_set_placeholder_text)(
        entry,
        cstr("Type a command or recent file… (Enter to run, Esc to close)").as_ptr(),
    );
    (gtk.gtk_box_pack_start)(root, entry, 0, 0, 8);
    let scroll = (gtk.gtk_scrolled_window_new)(std::ptr::null_mut(), std::ptr::null_mut());
    let list_box = (gtk.gtk_list_box_new)();
    gtk.set_accessible_name(list_box, "Command Palette Results");
    (gtk.gtk_container_add)(scroll, list_box);
    (gtk.gtk_box_pack_start)(root, scroll, 1, 1, 4);
    let mut state = Box::new(PaletteState {
        app: app_ptr,
        window,
        entry,
        list_box,
        filtered: Vec::new(),
    });
    populate_palette(&mut state, "");
    let state_ptr: GPointer = Box::into_raw(state).cast();
    (*app_ptr).palette_state = state_ptr;
    type Cb2 = unsafe extern "C" fn(GPointer, GPointer);
    type Cb3 = unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int;
    type CbRow = unsafe extern "C" fn(GPointer, GPointer, GPointer);
    let cb2 = |f: Cb2| -> GCallback { std::mem::transmute::<Cb2, GCallback>(f) };
    let cb3 = |f: Cb3| -> GCallback { std::mem::transmute::<Cb3, GCallback>(f) };
    let cbr = |f: CbRow| -> GCallback { std::mem::transmute::<CbRow, GCallback>(f) };
    gtk.connect(
        window,
        "destroy",
        cb2(callbacks::on_palette_destroy),
        state_ptr,
    );
    gtk.connect(
        window,
        "key-press-event",
        cb3(callbacks::on_palette_key_press),
        state_ptr,
    );
    gtk.connect(
        entry,
        "changed",
        cb2(callbacks::on_palette_changed),
        state_ptr,
    );
    gtk.connect(
        entry,
        "activate",
        cb2(callbacks::on_palette_activate),
        state_ptr,
    );
    gtk.connect(
        list_box,
        "row-activated",
        cbr(callbacks::on_palette_row_activated),
        state_ptr,
    );
    (gtk.gtk_widget_show_all)(window);
    (gtk.gtk_widget_grab_focus)(entry);
}

pub(super) unsafe fn close_command_palette_impl(app: &mut LinuxApp) {
    let state_ptr = app.palette_state as *mut PaletteState;
    if state_ptr.is_null() {
        return;
    }
    let window = (*state_ptr).window;
    // Clear palette_state and state.app before gtk_widget_destroy so on_palette_destroy
    // never dereferences *boxed.app while we hold &mut LinuxApp.
    (*state_ptr).app = std::ptr::null_mut();
    app.palette_state = std::ptr::null_mut();
    if !window.is_null() {
        (app.gtk.gtk_widget_destroy)(window);
    }
    if let Some(idx) = app.active_index() {
        (app.gtk.gtk_widget_grab_focus)(app.tabs[idx].src_view);
    }
}

unsafe extern "C" fn on_deferred_exit(data: *mut std::ffi::c_void) -> c_int {
    if data.is_null() {
        return 0;
    }
    let quit_fn = (*(data as *mut LinuxApp)).gtk.gtk_main_quit;
    if actions::on_delete_event(std::ptr::null_mut(), std::ptr::null_mut(), data) == 0 {
        (quit_fn)();
    }
    0
}

unsafe fn exit_app_graceful(app: &mut LinuxApp) {
    // Schedule on the next GTK main-loop turn so no `&mut LinuxApp` stays live
    // across `on_delete_event` if an unsaved-changes dialog runs a nested loop.
    let app_ptr: *mut std::ffi::c_void = (app as *mut LinuxApp).cast();
    (app.gtk.g_timeout_add)(0, on_deferred_exit, app_ptr);
}

pub(super) unsafe fn execute_core_command(app: &mut LinuxApp, cmd: C) {
    match cmd {
        C::OpenFile => {
            if let Some(p) = app.choose_file(GTK_FILE_CHOOSER_ACTION_OPEN, "Open File") {
                app.open_path(&p);
            }
        }
        C::SaveFile => app.save_active(false),
        C::CloseTab => actions::close_active_tab(app),
        C::Undo => reader_interactive::undo_active_tab(app),
        C::Redo => reader_interactive::redo_active_tab(app),
        C::FindInTab => actions::open_find_bar(app, false),
        C::ReplaceInTab => actions::open_find_bar(app, true),
        C::SelectAllOccurrences => multicursor_gtk::select_all_occurrences_active(app),
        C::JumpToMatchingBracket => bracket_task_gtk::jump_to_matching_bracket_active(app),
        C::SelectToMatchingBracket => bracket_task_gtk::select_to_matching_bracket_active(app),
        C::ToggleTaskCheckbox => bracket_task_gtk::toggle_task_checkbox_active(app),
        C::CompareAgainstDisk => disk_diff_gtk::compare_active_tab_against_disk(app),
        C::CopyRenderedHtml => disk_diff_gtk::copy_rendered_html_active_tab(app),
        C::ThemeDark => disk_diff_gtk::set_theme_active(app, ThemeMode::Dark),
        C::ThemeLight => disk_diff_gtk::set_theme_active(app, ThemeMode::Light),
        C::ThemePaper => disk_diff_gtk::set_theme_active(app, ThemeMode::Paper),
        C::ViewReaderMode => settings_io_gtk::apply_user_mode(app, ReaderMode::Reader),
        C::ViewSplitMode => settings_io_gtk::apply_user_mode(app, ReaderMode::Split),
        C::ViewSourceMode => settings_io_gtk::apply_user_mode(app, ReaderMode::Source),
        C::ToggleZeroPromptSession => settings_io_gtk::toggle_zero_prompt_session(app),
        C::ToggleLineNumbers => view_chrome_gtk::toggle_line_numbers_active(app),
        C::ToggleStatusBar => view_chrome_gtk::toggle_status_bar_active(app),
        C::SelectAll => view_chrome_gtk::select_all_active_tab(app),
        C::NextTab => view_chrome_gtk::cycle_tab_palette(app, true),
        C::PrevTab => view_chrome_gtk::cycle_tab_palette(app, false),
        C::OpenContainingFolder => view_chrome_gtk::open_containing_folder_active(app),
        C::ToggleAutoSave => window_and_tail_gtk::toggle_auto_save_active(app),
        C::ToggleFollowTail => window_and_tail_gtk::toggle_follow_tail_active(app),
        C::NewWindow => window_and_tail_gtk::open_new_window(app),
        C::MoveTabNewWindow => window_and_tail_gtk::move_tab_to_new_window(app),
        C::SetEncodingUtf8 => encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf8),
        C::SetEncodingUtf8Bom => {
            encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf8Bom)
        }
        C::SetEncodingUtf16Le => {
            encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf16Le)
        }
        C::SetEncodingUtf16Be => {
            encoding_eol_about_gtk::set_encoding_active(app, Encoding::Utf16Be)
        }
        C::SetEncodingAnsi => encoding_eol_about_gtk::set_encoding_active(app, Encoding::Ansi),
        C::SetLineEndingLf => encoding_eol_about_gtk::set_line_ending_active(app, LineEnding::Lf),
        C::SetLineEndingCrlf => {
            encoding_eol_about_gtk::set_line_ending_active(app, LineEnding::Crlf)
        }
        C::SetLineEndingCr => encoding_eol_about_gtk::set_line_ending_active(app, LineEnding::Cr),
        C::HelpAbout => encoding_eol_about_gtk::show_about_dialog(app),
        C::FindNext => find_bar::find_next_or_open(app, true),
        C::FindPrev => find_bar::find_next_or_open(app, false),
        C::MultiCursorAddBelow => multicursor_gtk::add_caret_below_active(app),
        C::MultiCursorAddAbove => multicursor_gtk::add_caret_above_active(app),
        C::MultiCursorClear => multicursor_gtk::clear_multi_cursor_active(app),
        C::MultiCursorColRight => multicursor_gtk::extend_column_active(app, 1),
        C::MultiCursorColLeft => multicursor_gtk::extend_column_active(app, -1),
        C::MultiCursorCopyColumn => multicursor_gtk::copy_column_block_active(app),
        C::MultiCursorPasteColumn => multicursor_gtk::paste_column_block_active(app),
        C::ThemeSystem => disk_diff_gtk::set_theme_active(app, ThemeMode::System),
        C::ExitApp => exit_app_graceful(app),
        C::ExitSplitCompare => watch_and_compare_gtk::exit_split_compare(app),
        C::EditCut => edit_ops_gtk::cut_active_tab(app),
        C::EditCopy => edit_ops_gtk::copy_active_tab(app),
        C::EditPaste => edit_ops_gtk::paste_active_tab(app),
        C::EditDelete => edit_ops_gtk::delete_selection_active_tab(app),
        C::OpenSettings => edit_ops_gtk::open_settings_file_active(app),
        C::EditFont => font_accent_gtk::choose_font_active(app),
        C::AccentSystem => font_accent_gtk::set_accent_mode_active(app, AccentMode::System),
        C::AccentPreset => font_accent_gtk::set_accent_mode_active(app, AccentMode::Preset),
        _ => {}
    }
}
