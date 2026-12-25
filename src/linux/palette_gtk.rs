//! Linux GTK 3 Command Palette (`Ctrl+K` / `Ctrl+Shift+P`) powered by `fuzzy_score`.

use std::ffi::{c_int, c_uint, CStr};

use notezero::core::command_palette::fuzzy_score;
use notezero::core::encoding::{Encoding, LineEnding};
use notezero::core::macros::{MacroLineOp, MacroStep};
use notezero::core::settings::ReaderMode;

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_ORIENTATION_VERTICAL, GTK_WINDOW_TOPLEVEL,
};
use crate::linux::{
    actions, export_ui, find_in_files_dialog, fold_gutter_gtk, macros_gtk, watch_and_compare_gtk,
    LinuxApp,
};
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
    MacroToggleRecord,
    MacroPlayback,
    MacroSave,
    MacroLoad,
    CleanAiOutput,
    FormatJson,
    SortLinesAsc,
    DedupeLines,
    RemoveEmptyLines,
    TrimTrailingWhitespace,
    SpellcheckDocument,
    ToggleSpellcheck,
    PrintDocument,
    PrintPreview,
    WorkspaceToggle,
    WorkspaceOpenFolder,
    WorkspaceRefresh,
    WorkspaceQuickOpen,
    GoToLine,
    ToggleFocusMode,
    ToggleTypewriterMode,
    ReopenClosedTab,
    ToggleReadOnly,
    CopyFilePath,
    CloseOtherTabs,
    CloseTabsToRight,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinuxPaletteCommand {
    pub(crate) id: LinuxCommandId,
    pub(crate) label: &'static str,
    pub(crate) shortcut: &'static str,
}
const fn cmd(
    id: LinuxCommandId,
    label: &'static str,
    shortcut: &'static str,
) -> LinuxPaletteCommand {
    LinuxPaletteCommand {
        id,
        label,
        shortcut,
    }
}
use LinuxCommandId as C;
pub(crate) const LINUX_PALETTE_COMMANDS: &[LinuxPaletteCommand] = &[
    cmd(
        C::ToggleOutline,
        "View: Toggle Document / Code Outline Sidebar",
        "Ctrl+Shift+O",
    ),
    cmd(
        C::ToggleBookmark,
        "Bookmarks: Toggle Bookmark on Current Line",
        "Ctrl+F2",
    ),
    cmd(C::NextBookmark, "Bookmarks: Jump to Next Bookmark", "F2"),
    cmd(
        C::PrevBookmark,
        "Bookmarks: Jump to Previous Bookmark",
        "Shift+F2",
    ),
    cmd(
        C::ClearBookmarks,
        "Bookmarks: Clear All Bookmarks in Tab",
        "",
    ),
    cmd(
        C::CycleEncoding,
        "Encoding: Cycle File Encoding (UTF-8 / BOM / UTF-16 / ANSI)",
        "",
    ),
    cmd(
        C::CycleLineEnding,
        "Line Ending: Cycle EOL (LF / CRLF / CR)",
        "",
    ),
    cmd(C::ToggleWordWrap, "View: Toggle Word Wrap", "Alt+Z"),
    cmd(C::CycleTheme, "Theme: Cycle Dark / Light / Paper", ""),
    cmd(
        C::CycleViewMode,
        "View: Cycle Split / Reader / Source",
        "F11",
    ),
    cmd(
        C::FindInFiles,
        "Search: Find / Replace in Files",
        "Ctrl+Shift+F",
    ),
    cmd(C::ExportHtml, "Export: Save Rendered HTML", "Ctrl+E"),
    cmd(C::ExportPdf, "Export: Save Rendered PDF", "Alt+Ctrl+E"),
    cmd(C::NewTab, "File: New Tab", "Ctrl+N"),
    cmd(C::SaveAs, "File: Save As…", "Ctrl+Shift+S"),
    cmd(C::ToggleFold, "Code: Toggle Fold at Cursor", "Ctrl+Shift+["),
    cmd(C::UnfoldAll, "Code: Unfold All Regions", "Ctrl+Shift+]"),
    cmd(C::ReloadFromDisk, "File: Reload Active Tab from Disk", ""),
    cmd(
        C::ToggleSplitCompare,
        "Compare: Toggle Split-View Two-Document Compare",
        "Ctrl+Alt+D",
    ),
    cmd(
        C::ToggleCloneView,
        "View: Clone Active Tab to Other View",
        "Ctrl+Alt+C",
    ),
    cmd(
        C::NextDiffHunk,
        "Compare: Jump to Next Difference Hunk",
        "Alt+F7",
    ),
    cmd(
        C::PrevDiffHunk,
        "Compare: Jump to Previous Difference Hunk",
        "Shift+Alt+F7",
    ),
    cmd(
        C::MacroToggleRecord,
        "Macro: Start / Stop Recording",
        "Ctrl+Shift+R",
    ),
    cmd(
        C::MacroPlayback,
        "Macro: Playback Last Recorded Macro",
        "Ctrl+Alt+P",
    ),
    cmd(C::MacroSave, "Macro: Save Macro (.nzmacro)…", ""),
    cmd(C::MacroLoad, "Macro: Load Macro (.nzmacro)…", ""),
    cmd(C::CleanAiOutput, "Transform: Clean AI Output", ""),
    cmd(C::FormatJson, "Transform: Format JSON Pretty", ""),
    cmd(C::SortLinesAsc, "Lines: Sort Lines Ascending", ""),
    cmd(C::DedupeLines, "Lines: Remove Duplicate Lines", ""),
    cmd(C::RemoveEmptyLines, "Lines: Remove Empty Lines", ""),
    cmd(
        C::TrimTrailingWhitespace,
        "Lines: Trim Trailing Whitespace",
        "",
    ),
    cmd(
        C::SpellcheckDocument,
        "Tools: Spellcheck Active Document",
        "F7",
    ),
    cmd(
        C::ToggleSpellcheck,
        "Tools: Toggle OS Spellcheck for Code Files",
        "",
    ),
    cmd(
        C::PrintDocument,
        "File: Print Active Document (CUPS / Visual PDF)",
        "Ctrl+P",
    ),
    cmd(C::PrintPreview, "File: Print Preview (Visual PDF)", ""),
    cmd(
        C::WorkspaceToggle,
        "View: Toggle Workspace Tree Sidebar",
        "Ctrl+B",
    ),
    cmd(
        C::WorkspaceOpenFolder,
        "Workspace: Open Folder as Workspace…",
        "",
    ),
    cmd(C::WorkspaceRefresh, "Workspace: Refresh Folder Tree", ""),
    cmd(
        C::WorkspaceQuickOpen,
        "Workspace: Quick Open File…",
        "Ctrl+Alt+O",
    ),
    cmd(C::GoToLine, "Navigation: Go To Line…", "Ctrl+G"),
    cmd(C::ToggleFocusMode, "View: Toggle Focus Mode (Typora)", "F8"),
    cmd(
        C::ToggleTypewriterMode,
        "View: Toggle Typewriter Mode (Typora)",
        "F9",
    ),
    cmd(C::ReopenClosedTab, "Tab: Reopen Closed Tab", "Ctrl+Shift+T"),
    cmd(
        C::ToggleReadOnly,
        "File: Toggle Read-Only Mode",
        "Ctrl+Alt+R",
    ),
    cmd(C::CopyFilePath, "File: Copy Active File Path", ""),
    cmd(C::CloseOtherTabs, "Tab: Close Other Clean Tabs", ""),
    cmd(
        C::CloseTabsToRight,
        "Tab: Close Clean Tabs to the Right",
        "",
    ),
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
            let score_combo = (!cmd.shortcut.is_empty())
                .then(|| fuzzy_score(trimmed, &format!("{} {}", cmd.label, cmd.shortcut)))
                .flatten();
            let mut best = score_label.into_iter().chain(score_combo).max()?;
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
    use crate::linux::outline_and_bookmarks_gtk as ob;
    match cmd {
        C::ToggleOutline => ob::toggle_outline(app),
        C::ToggleBookmark => ob::toggle_bookmark_active(app),
        C::NextBookmark => ob::navigate_bookmark_active(app, true),
        C::PrevBookmark => ob::navigate_bookmark_active(app, false),
        C::ClearBookmarks => ob::clear_bookmarks_active(app),
        C::CycleEncoding => ob::cycle_encoding_active(app),
        C::CycleLineEnding => ob::cycle_line_ending_active(app),
        C::ToggleWordWrap => actions::toggle_word_wrap(app),
        C::CycleTheme => actions::cycle_theme(app),
        C::CycleViewMode => {
            app.mode = match app.mode {
                ReaderMode::Split => ReaderMode::Reader,
                ReaderMode::Reader => ReaderMode::Source,
                ReaderMode::Source => ReaderMode::Split,
            };
            app.apply_mode_to_all_tabs();
        }
        C::FindInFiles => find_in_files_dialog::open_dialog(app),
        C::ExportHtml => export_ui::export_active_tab(app, export_ui::ExportKind::Html),
        C::ExportPdf => export_ui::export_active_tab(app, export_ui::ExportKind::Pdf),
        C::NewTab => app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf),
        C::SaveAs => app.save_active(true),
        C::ToggleFold => fold_gutter_gtk::toggle_fold_at_cursor(app),
        C::UnfoldAll => fold_gutter_gtk::unfold_all_active(app),
        C::ReloadFromDisk => watch_and_compare_gtk::reload_active_tab_from_disk(app),
        C::ToggleSplitCompare => watch_and_compare_gtk::toggle_split_compare(app),
        C::ToggleCloneView => watch_and_compare_gtk::toggle_clone_view(app),
        C::NextDiffHunk => watch_and_compare_gtk::navigate_diff_hunk(app, true),
        C::PrevDiffHunk => watch_and_compare_gtk::navigate_diff_hunk(app, false),
        C::MacroToggleRecord => macros_gtk::toggle_macro_recording_active(app),
        C::MacroPlayback => macros_gtk::playback_macro_active(app),
        C::MacroSave => macros_gtk::save_macro_dialog(app),
        C::MacroLoad => macros_gtk::load_macro_dialog(app),
        C::CleanAiOutput => {
            macros_gtk::run_macro_step_active(app, MacroStep::CleanAi, "Cleaned AI output")
        }
        C::FormatJson => {
            macros_gtk::run_macro_step_active(app, MacroStep::FormatJson, "Formatted JSON")
        }
        C::SortLinesAsc | C::DedupeLines | C::RemoveEmptyLines | C::TrimTrailingWhitespace => {
            let (op, msg) = match cmd {
                C::SortLinesAsc => (MacroLineOp::SortAsc, "Sorted lines"),
                C::DedupeLines => (MacroLineOp::Dedupe, "Removed duplicates"),
                C::RemoveEmptyLines => (MacroLineOp::RemoveEmpty, "Removed empty lines"),
                _ => (MacroLineOp::TrimTrailing, "Trimmed trailing whitespace"),
            };
            macros_gtk::run_macro_step_active(app, MacroStep::LineOp(op), msg);
        }
        C::SpellcheckDocument => crate::linux::spellcheck_gtk::run_spellcheck_active_tab(app),
        C::ToggleSpellcheck => crate::linux::spellcheck_gtk::toggle_spellcheck_active(app),
        C::PrintDocument => crate::linux::print_gtk::print_active_tab(app),
        C::PrintPreview => crate::linux::print_gtk::print_preview_active_tab(app),
        C::WorkspaceToggle => crate::linux::workspace_tree_gtk::toggle_workspace_tree(app),
        C::WorkspaceOpenFolder => {
            crate::linux::workspace_tree_gtk::open_workspace_folder_dialog(app)
        }
        C::WorkspaceRefresh => crate::linux::workspace_tree_gtk::refresh_workspace(app),
        C::WorkspaceQuickOpen => crate::linux::workspace_tree_gtk::open_quick_open_dialog(app),
        C::GoToLine => crate::linux::focus_and_goto_gtk::open_goto_line_dialog(app),
        C::ToggleFocusMode => crate::linux::focus_and_goto_gtk::toggle_focus_mode(app),
        C::ToggleTypewriterMode => crate::linux::focus_and_goto_gtk::toggle_typewriter_mode(app),
        C::ReopenClosedTab => crate::linux::tab_ops_gtk::reopen_closed_tab(app),
        C::ToggleReadOnly => crate::linux::tab_ops_gtk::toggle_read_only_active(app),
        C::CopyFilePath => crate::linux::tab_ops_gtk::copy_active_tab_path(app),
        C::CloseOtherTabs => crate::linux::tab_ops_gtk::close_other_tabs(app),
        C::CloseTabsToRight => crate::linux::tab_ops_gtk::close_tabs_to_right(app),
    }
}
unsafe extern "C" fn on_palette_changed(_entry: GPointer, data: GPointer) {
    if data.is_null() {
        return;
    }
    let state = &mut *(data as *mut PaletteState);
    let raw = ((*(state.app)).gtk.gtk_entry_get_text)(state.entry);
    let query = if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    };
    populate_palette(state, &query);
}
unsafe extern "C" fn on_palette_activate(_entry: GPointer, data: GPointer) {
    let s = data as *mut PaletteState;
    if s.is_null() {
        return;
    }
    let gtk = &(*(*s).app).gtk;
    let sel = (gtk.gtk_list_box_get_selected_row)((*s).list_box);
    let idx = if sel.is_null() {
        0
    } else {
        (gtk.gtk_list_box_row_get_index)(sel).max(0) as usize
    };
    if let Some(cmd_id) = (&*s).filtered.get(idx).copied() {
        run_command_and_close(s, cmd_id);
    }
}
unsafe extern "C" fn on_palette_row_activated(_lb: GPointer, row: GPointer, data: GPointer) {
    let s = data as *mut PaletteState;
    if row.is_null() || s.is_null() {
        return;
    }
    let idx = ((*(*s).app).gtk.gtk_list_box_row_get_index)(row);
    if let Some(cmd_id) = usize::try_from(idx)
        .ok()
        .and_then(|i| (&*s).filtered.get(i).copied())
    {
        run_command_and_close(s, cmd_id);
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
            LinuxCommandId::ReloadFromDisk,
            LinuxCommandId::ToggleSplitCompare,
            LinuxCommandId::ToggleCloneView,
            LinuxCommandId::NextDiffHunk,
            LinuxCommandId::PrevDiffHunk,
            LinuxCommandId::MacroToggleRecord,
            LinuxCommandId::MacroPlayback,
            LinuxCommandId::MacroSave,
            LinuxCommandId::MacroLoad,
            LinuxCommandId::SpellcheckDocument,
            LinuxCommandId::ToggleSpellcheck,
            LinuxCommandId::WorkspaceToggle,
            LinuxCommandId::WorkspaceOpenFolder,
            LinuxCommandId::WorkspaceRefresh,
            LinuxCommandId::WorkspaceQuickOpen,
        ] {
            assert!(ids.contains(&required), "missing {required:?} in palette");
        }
    }
    #[test]
    fn palette_fuzzy_filter_ranks_outline_bookmark_encoding_and_eol() {
        for (q, expected) in [
            ("outline", C::ToggleOutline),
            ("OUTLINE", C::ToggleOutline),
            ("Encoding", C::CycleEncoding),
            ("eol", C::CycleLineEnding),
            ("clear bookmark", C::ClearBookmarks),
            ("next bookmark", C::NextBookmark),
            ("prev bookmark", C::PrevBookmark),
            ("reload", C::ReloadFromDisk),
            ("split-view", C::ToggleSplitCompare),
            ("clone", C::ToggleCloneView),
            ("record", C::MacroToggleRecord),
            ("playback", C::MacroPlayback),
            ("save macro", C::MacroSave),
            ("load macro", C::MacroLoad),
            ("spellcheck", C::SpellcheckDocument),
            ("workspace tree", C::WorkspaceToggle),
            ("quick open", C::WorkspaceQuickOpen),
        ] {
            assert_eq!(
                filter_linux_palette_commands(q).first().map(|c| c.id),
                Some(expected),
                "query {q:?}"
            );
        }
        assert!(filter_linux_palette_commands("zzzzzz_no_match").is_empty());
    }
}
