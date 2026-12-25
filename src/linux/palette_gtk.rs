//! Linux GTK 3 Command Palette (`Ctrl+K` / `Ctrl+Shift+P`) powered by `fuzzy_score`.

use std::ffi::{c_int, c_uint, CStr};

use notezero::core::command_palette::fuzzy_score;
use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::settings::ReaderMode;

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_ORIENTATION_VERTICAL, GTK_WINDOW_TOPLEVEL,
};
use crate::linux::{actions, export_ui, find_in_files_dialog, fold_gutter_gtk, LinuxApp};

const GDK_KEY_ESCAPE: c_uint = 0xff1b;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinuxCommandId {
    ToggleOutline,
    ToggleBookmark,
    NextBookmark,
    PrevBookmark,
    ClearBookmarks,
    CycleEncoding,
    CycleLineEnding,
    ToggleWordWrap,
    CycleTheme,
    CycleViewMode,
    FindInFiles,
    ExportHtml,
    ExportPdf,
    NewTab,
    SaveAs,
    ToggleFold,
    UnfoldAll,
    ReloadFromDisk,
    ToggleSplitCompare,
    ToggleCloneView,
    NextDiffHunk,
    PrevDiffHunk,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct LinuxPaletteCommand {
    pub(crate) id: LinuxCommandId,
    pub(crate) label: &'static str,
    pub(crate) shortcut: &'static str,
}

pub(crate) const LINUX_PALETTE_COMMANDS: &[LinuxPaletteCommand] = &[
    LinuxPaletteCommand {
        id: LinuxCommandId::ToggleOutline,
        label: "View: Toggle Document / Code Outline Sidebar",
        shortcut: "Ctrl+Shift+O",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ToggleBookmark,
        label: "Bookmarks: Toggle Bookmark on Current Line",
        shortcut: "Ctrl+F2",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::NextBookmark,
        label: "Bookmarks: Jump to Next Bookmark",
        shortcut: "F2",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::PrevBookmark,
        label: "Bookmarks: Jump to Previous Bookmark",
        shortcut: "Shift+F2",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ClearBookmarks,
        label: "Bookmarks: Clear All Bookmarks in Tab",
        shortcut: "",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::CycleEncoding,
        label: "Encoding: Cycle File Encoding (UTF-8 / BOM / UTF-16 / ANSI)",
        shortcut: "",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::CycleLineEnding,
        label: "Line Ending: Cycle EOL (LF / CRLF / CR)",
        shortcut: "",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ToggleWordWrap,
        label: "View: Toggle Word Wrap",
        shortcut: "Alt+Z",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::CycleTheme,
        label: "Theme: Cycle Dark / Light / Paper",
        shortcut: "",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::CycleViewMode,
        label: "View: Cycle Split / Reader / Source",
        shortcut: "F11",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::FindInFiles,
        label: "Search: Find / Replace in Files",
        shortcut: "Ctrl+Shift+F",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ExportHtml,
        label: "Export: Save Rendered HTML",
        shortcut: "Ctrl+E",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ExportPdf,
        label: "Export: Save Rendered PDF",
        shortcut: "Alt+Ctrl+E",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::NewTab,
        label: "File: New Tab",
        shortcut: "Ctrl+N",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::SaveAs,
        label: "File: Save As…",
        shortcut: "Ctrl+Shift+S",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ToggleFold,
        label: "Code: Toggle Fold at Cursor",
        shortcut: "Ctrl+Shift+[",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::UnfoldAll,
        label: "Code: Unfold All Regions",
        shortcut: "Ctrl+Shift+]",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ReloadFromDisk,
        label: "File: Reload Active Tab from Disk",
        shortcut: "",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ToggleSplitCompare,
        label: "Compare: Toggle Split-View Two-Document Compare",
        shortcut: "Ctrl+Alt+D",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::ToggleCloneView,
        label: "View: Clone Active Tab to Other View",
        shortcut: "Ctrl+Alt+C",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::NextDiffHunk,
        label: "Compare: Jump to Next Difference Hunk",
        shortcut: "Alt+F7",
    },
    LinuxPaletteCommand {
        id: LinuxCommandId::PrevDiffHunk,
        label: "Compare: Jump to Previous Difference Hunk",
        shortcut: "Shift+Alt+F7",
    },
];

/// Fuzzy-filters and ranks Linux Command Palette entries using `core::command_palette::fuzzy_score`,
/// boosting contiguous case-insensitive substring matches so exact words outrank scattered matches.
pub(crate) fn filter_linux_palette_commands(query: &str) -> Vec<&'static LinuxPaletteCommand> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return LINUX_PALETTE_COMMANDS.iter().collect();
    }
    let q_lower = trimmed.to_ascii_lowercase();
    let mut scored: Vec<(i32, usize, &'static LinuxPaletteCommand)> = LINUX_PALETTE_COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(idx, cmd)| {
            let score_label = fuzzy_score(trimmed, cmd.label);
            let score_combo = if cmd.shortcut.is_empty() {
                None
            } else {
                fuzzy_score(trimmed, &format!("{} {}", cmd.label, cmd.shortcut))
            };
            let mut best = match (score_label, score_combo) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            }?;
            if cmd.label.to_ascii_lowercase().contains(&q_lower) {
                best = best.saturating_add(500);
            }
            Some((best, idx, cmd))
        })
        .collect();
    notezero::core::compact_sort_by(&mut scored, |a, b| {
        b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1))
    });
    scored.into_iter().map(|(_, _, cmd)| cmd).collect()
}

struct PaletteState {
    app: *mut LinuxApp,
    window: GtkWidget,
    entry: GtkWidget,
    list_box: GtkWidget,
    filtered: Vec<LinuxCommandId>,
}

unsafe extern "C" fn destroy_child_widget(child: GtkWidget, gtk_ptr: GPointer) {
    let gtk = &*(gtk_ptr as *const GtkLib);
    (gtk.gtk_widget_destroy)(child);
}

/// Opens (or focuses if already open) the non-blocking Linux GTK 3 Command Palette.
pub(crate) unsafe fn open_command_palette(app: &mut LinuxApp) {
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
        cstr("Type a command… (Enter to run, Esc to close)").as_ptr(),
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

    let cb2 = |f: unsafe extern "C" fn(GPointer, GPointer)| -> GCallback {
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(f)
    };
    gtk.connect(window, "destroy", cb2(on_palette_destroy), state_ptr);
    gtk.connect(
        window,
        "key-press-event",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int, GCallback>(
            on_palette_key_press,
        ),
        state_ptr,
    );
    gtk.connect(entry, "changed", cb2(on_palette_changed), state_ptr);
    gtk.connect(entry, "activate", cb2(on_palette_activate), state_ptr);
    gtk.connect(
        list_box,
        "row-activated",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), GCallback>(
            on_palette_row_activated,
        ),
        state_ptr,
    );

    (gtk.gtk_widget_show_all)(window);
    (gtk.gtk_widget_grab_focus)(entry);
}

unsafe fn populate_palette(state: &mut PaletteState, query: &str) {
    let app = &*state.app;
    let gtk_ptr: GPointer = (&app.gtk as *const GtkLib).cast_mut().cast();
    (app.gtk.gtk_container_foreach)(state.list_box, destroy_child_widget, gtk_ptr);
    state.filtered.clear();

    let matches = filter_linux_palette_commands(query);
    if matches.is_empty() {
        let lbl = (app.gtk.gtk_label_new)(cstr("(No matching commands)").as_ptr());
        (app.gtk.gtk_label_set_xalign)(lbl, 0.0);
        (app.gtk.gtk_list_box_insert)(state.list_box, lbl, -1);
    } else {
        for cmd in matches {
            let row_text = if cmd.shortcut.is_empty() {
                cmd.label.to_owned()
            } else {
                format!("{}   [{}]", cmd.label, cmd.shortcut)
            };
            let lbl = (app.gtk.gtk_label_new)(cstr(&row_text).as_ptr());
            (app.gtk.gtk_label_set_xalign)(lbl, 0.0);
            (app.gtk.gtk_list_box_insert)(state.list_box, lbl, -1);
            state.filtered.push(cmd.id);
        }
    }
    (app.gtk.gtk_widget_show_all)(state.list_box);
}

/// Closes the Command Palette if currently open (safe no-op if closed).
pub(crate) unsafe fn close_command_palette(app: &mut LinuxApp) {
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

unsafe fn run_command_and_close(state_ptr: *mut PaletteState, cmd_id: LinuxCommandId) {
    if state_ptr.is_null() {
        return;
    }
    let app_ptr = (*state_ptr).app;
    let window = (*state_ptr).window;
    if app_ptr.is_null() || window.is_null() {
        return;
    }
    // Destroy the palette window via raw pointer (with zero live &PaletteState reference)
    // so on_palette_destroy safely frees Box<PaletteState> before running the command.
    ((*app_ptr).gtk.gtk_widget_destroy)(window);
    execute_linux_command(&mut *app_ptr, cmd_id);
}

unsafe fn execute_linux_command(app: &mut LinuxApp, cmd: LinuxCommandId) {
    match cmd {
        LinuxCommandId::ToggleOutline => {
            crate::linux::outline_and_bookmarks_gtk::toggle_outline(app);
        }
        LinuxCommandId::ToggleBookmark => {
            crate::linux::outline_and_bookmarks_gtk::toggle_bookmark_active(app);
        }
        LinuxCommandId::NextBookmark => {
            crate::linux::outline_and_bookmarks_gtk::navigate_bookmark_active(app, true);
        }
        LinuxCommandId::PrevBookmark => {
            crate::linux::outline_and_bookmarks_gtk::navigate_bookmark_active(app, false);
        }
        LinuxCommandId::ClearBookmarks => {
            crate::linux::outline_and_bookmarks_gtk::clear_bookmarks_active(app);
        }
        LinuxCommandId::CycleEncoding => {
            crate::linux::outline_and_bookmarks_gtk::cycle_encoding_active(app);
        }
        LinuxCommandId::CycleLineEnding => {
            crate::linux::outline_and_bookmarks_gtk::cycle_line_ending_active(app);
        }
        LinuxCommandId::ToggleWordWrap => actions::toggle_word_wrap(app),
        LinuxCommandId::CycleTheme => actions::cycle_theme(app),
        LinuxCommandId::CycleViewMode => {
            app.mode = match app.mode {
                ReaderMode::Split => ReaderMode::Reader,
                ReaderMode::Reader => ReaderMode::Source,
                ReaderMode::Source => ReaderMode::Split,
            };
            app.apply_mode_to_all_tabs();
        }
        LinuxCommandId::FindInFiles => find_in_files_dialog::open_dialog(app),
        LinuxCommandId::ExportHtml => {
            export_ui::export_active_tab(app, export_ui::ExportKind::Html)
        }
        LinuxCommandId::ExportPdf => export_ui::export_active_tab(app, export_ui::ExportKind::Pdf),
        LinuxCommandId::NewTab => app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf),
        LinuxCommandId::SaveAs => app.save_active(true),
        LinuxCommandId::ToggleFold => fold_gutter_gtk::toggle_fold_at_cursor(app),
        LinuxCommandId::UnfoldAll => fold_gutter_gtk::unfold_all_active(app),
        LinuxCommandId::ReloadFromDisk => {
            crate::linux::watch_and_compare_gtk::reload_active_tab_from_disk(app)
        }
        LinuxCommandId::ToggleSplitCompare => {
            crate::linux::watch_and_compare_gtk::toggle_split_compare(app)
        }
        LinuxCommandId::ToggleCloneView => {
            crate::linux::watch_and_compare_gtk::toggle_clone_view(app)
        }
        LinuxCommandId::NextDiffHunk => {
            crate::linux::watch_and_compare_gtk::navigate_diff_hunk(app, true)
        }
        LinuxCommandId::PrevDiffHunk => {
            crate::linux::watch_and_compare_gtk::navigate_diff_hunk(app, false)
        }
    }
}

unsafe extern "C" fn on_palette_changed(_entry: GPointer, data: GPointer) {
    if data.is_null() {
        return;
    }
    let state = &mut *(data as *mut PaletteState);
    let app = &*state.app;
    let raw = (app.gtk.gtk_entry_get_text)(state.entry);
    let query = if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    };
    populate_palette(state, &query);
}

unsafe extern "C" fn on_palette_activate(_entry: GPointer, data: GPointer) {
    let state_ptr = data as *mut PaletteState;
    if state_ptr.is_null() {
        return;
    }
    let cmd_opt = {
        let state = &*state_ptr;
        let app = &*state.app;
        let selected = (app.gtk.gtk_list_box_get_selected_row)(state.list_box);
        let idx = if selected.is_null() {
            0usize
        } else {
            let raw_idx = (app.gtk.gtk_list_box_row_get_index)(selected);
            if raw_idx >= 0 {
                raw_idx as usize
            } else {
                0usize
            }
        };
        state.filtered.get(idx).copied()
    };
    if let Some(cmd_id) = cmd_opt {
        run_command_and_close(state_ptr, cmd_id);
    }
}

unsafe extern "C" fn on_palette_row_activated(_lb: GPointer, row: GPointer, data: GPointer) {
    let state_ptr = data as *mut PaletteState;
    if row.is_null() || state_ptr.is_null() {
        return;
    }
    let cmd_opt = {
        let state = &*state_ptr;
        let app = &*state.app;
        let idx = (app.gtk.gtk_list_box_row_get_index)(row);
        if idx >= 0 {
            state.filtered.get(idx as usize).copied()
        } else {
            None
        }
    };
    if let Some(cmd_id) = cmd_opt {
        run_command_and_close(state_ptr, cmd_id);
    }
}

unsafe extern "C" fn on_palette_key_press(_w: GPointer, ev: GPointer, data: GPointer) -> c_int {
    let state_ptr = data as *mut PaletteState;
    if ev.is_null() || state_ptr.is_null() {
        return 0;
    }
    let app_ptr = (*state_ptr).app;
    let window = (*state_ptr).window;
    if app_ptr.is_null() || window.is_null() {
        return 0;
    }
    let mut keyval: c_uint = 0;
    ((*app_ptr).gtk.gdk_event_get_keyval)(ev, &mut keyval);
    if keyval == GDK_KEY_ESCAPE {
        ((*app_ptr).gtk.gtk_widget_destroy)(window);
        return 1;
    }
    0
}

unsafe extern "C" fn on_palette_destroy(_w: GPointer, data: GPointer) {
    if data.is_null() {
        return;
    }
    let boxed: Box<PaletteState> = Box::from_raw(data as *mut PaletteState);
    if !boxed.app.is_null() && (*boxed.app).palette_state == data {
        (*boxed.app).palette_state = std::ptr::null_mut();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_empty_query_returns_all_unique_commands() {
        let all = filter_linux_palette_commands("");
        let ws = filter_linux_palette_commands("   ");
        assert_eq!(all.len(), LINUX_PALETTE_COMMANDS.len());
        assert_eq!(ws.len(), all.len());
        assert!(all.len() >= 15);
        for (i, a) in all.iter().enumerate() {
            assert!(!a.label.is_empty());
            for b in all.iter().skip(i + 1) {
                assert_ne!(a.id, b.id, "duplicate LinuxCommandId in palette");
            }
        }
        let ids: Vec<LinuxCommandId> = all.iter().map(|c| c.id).collect();
        for required in [
            LinuxCommandId::ToggleOutline,
            LinuxCommandId::ToggleBookmark,
            LinuxCommandId::NextBookmark,
            LinuxCommandId::PrevBookmark,
            LinuxCommandId::ClearBookmarks,
            LinuxCommandId::CycleEncoding,
            LinuxCommandId::CycleLineEnding,
            LinuxCommandId::ReloadFromDisk,
            LinuxCommandId::ToggleSplitCompare,
            LinuxCommandId::ToggleCloneView,
            LinuxCommandId::NextDiffHunk,
            LinuxCommandId::PrevDiffHunk,
        ] {
            assert!(ids.contains(&required), "missing {required:?} in palette");
        }
    }

    #[test]
    fn palette_fuzzy_filter_ranks_outline_bookmark_encoding_and_eol() {
        assert_eq!(
            filter_linux_palette_commands("outline")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::ToggleOutline)
        );
        assert_eq!(
            filter_linux_palette_commands("OUTLINE")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::ToggleOutline)
        );
        assert_eq!(
            filter_linux_palette_commands("Encoding")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::CycleEncoding)
        );
        assert_eq!(
            filter_linux_palette_commands("eol").first().map(|c| c.id),
            Some(LinuxCommandId::CycleLineEnding)
        );
        assert_eq!(
            filter_linux_palette_commands("clear bookmark")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::ClearBookmarks)
        );
        assert_eq!(
            filter_linux_palette_commands("next bookmark")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::NextBookmark)
        );
        assert_eq!(
            filter_linux_palette_commands("prev bookmark")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::PrevBookmark)
        );
        assert_eq!(
            filter_linux_palette_commands("reload")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::ReloadFromDisk)
        );
        assert_eq!(
            filter_linux_palette_commands("split-view")
                .first()
                .map(|c| c.id),
            Some(LinuxCommandId::ToggleSplitCompare)
        );
        assert_eq!(
            filter_linux_palette_commands("clone").first().map(|c| c.id),
            Some(LinuxCommandId::ToggleCloneView)
        );
        assert!(filter_linux_palette_commands("zzzzzz_no_match").is_empty());
    }
}
