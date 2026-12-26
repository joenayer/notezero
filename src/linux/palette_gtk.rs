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
    InvertBookmarks,
    CopyBookmarkedLines,
    CutBookmarkedLines,
    DeleteBookmarkedLines,
    DeleteUnbookmarkedLines,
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
    SaveAll,
    ToggleFold,
    FoldAll,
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
    PasteClean,
    InsertTimeDate,
    FormatJson,
    MinifyJson,
    ValidateJson,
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
    ToggleSecretShield,
    CopyRedacted,
    ToggleSyncScroll,
    ClearRecentFiles,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinuxPaletteCommand {
    pub(crate) id: LinuxCommandId,
    pub(crate) label: &'static str,
    pub(crate) shortcut: &'static str,
}
macro_rules! palette_cmds {
    ($($id:expr => ($label:expr, $shortcut:expr);)*) => {
        &[$(LinuxPaletteCommand { id: $id, label: $label, shortcut: $shortcut }),*]
    };
}
use LinuxCommandId as C;
pub(crate) const LINUX_PALETTE_COMMANDS: &[LinuxPaletteCommand] = palette_cmds! {
    C::ToggleOutline => ("View: Toggle Document / Code Outline Sidebar", "Ctrl+Shift+O");
    C::ToggleBookmark => ("Bookmarks: Toggle Bookmark on Current Line", "Ctrl+F2");
    C::NextBookmark => ("Bookmarks: Jump to Next Bookmark", "F2");
    C::PrevBookmark => ("Bookmarks: Jump to Previous Bookmark", "Shift+F2");
    C::ClearBookmarks => ("Bookmarks: Clear All Bookmarks in Tab", "");
    C::InvertBookmarks => ("Bookmarks: Invert Bookmarks", "");
    C::CopyBookmarkedLines => ("Bookmarks: Copy Bookmarked Lines", "");
    C::CutBookmarkedLines => ("Bookmarks: Cut Bookmarked Lines", "");
    C::DeleteBookmarkedLines => ("Bookmarks: Remove Bookmarked Lines", "");
    C::DeleteUnbookmarkedLines => ("Bookmarks: Remove Unmarked Lines", "");
    C::CycleEncoding => ("Encoding: Cycle File Encoding (UTF-8 / BOM / UTF-16 / ANSI)", "");
    C::CycleLineEnding => ("Line Ending: Cycle EOL (LF / CRLF / CR)", "");
    C::ToggleWordWrap => ("View: Toggle Word Wrap", "Alt+Z");
    C::CycleTheme => ("Theme: Cycle Dark / Light / Paper", "");
    C::CycleViewMode => ("View: Cycle Split / Reader / Source", "F11");
    C::FindInFiles => ("Search: Find / Replace in Files", "Ctrl+Shift+F");
    C::ExportHtml => ("Export: Save Rendered HTML", "Ctrl+E");
    C::ExportPdf => ("Export: Save Rendered PDF", "Alt+Ctrl+E");
    C::NewTab => ("File: New Tab", "Ctrl+N");
    C::SaveAs => ("File: Save As…", "Ctrl+Shift+S");
    C::SaveAll => ("File: Save All Open Tabs", "Ctrl+Alt+S");
    C::ToggleFold => ("Code: Toggle Fold at Cursor", "Ctrl+Shift+[");
    C::FoldAll => ("Code: Fold All Regions", "Ctrl+Alt+0");
    C::UnfoldAll => ("Code: Unfold All Regions", "Ctrl+Shift+]");
    C::ReloadFromDisk => ("File: Reload Active Tab from Disk", "");
    C::ToggleSplitCompare => ("Compare: Toggle Split-View Two-Document Compare", "Ctrl+Alt+D");
    C::ToggleCloneView => ("View: Clone Active Tab to Other View", "Ctrl+Alt+C");
    C::NextDiffHunk => ("Compare: Jump to Next Difference Hunk", "Alt+F7");
    C::PrevDiffHunk => ("Compare: Jump to Previous Difference Hunk", "Shift+Alt+F7");
    C::MacroToggleRecord => ("Macro: Start / Stop Recording", "Ctrl+Shift+R");
    C::MacroPlayback => ("Macro: Playback Last Recorded Macro", "Ctrl+Alt+P");
    C::MacroSave => ("Macro: Save Macro (.nzmacro)…", "");
    C::MacroLoad => ("Macro: Load Macro (.nzmacro)…", "");
    C::CleanAiOutput => ("Transform: Clean AI Output", "Ctrl+Shift+K");
    C::PasteClean => ("Edit: Paste Clean (Strip AI Artifacts)", "Ctrl+Shift+V");
    C::InsertTimeDate => ("Edit: Insert Time/Date", "F5");
    C::FormatJson => ("Transform: Format JSON Pretty", "Ctrl+Shift+J");
    C::MinifyJson => ("Transform: Minify JSON", "");
    C::ValidateJson => ("Transform: Validate JSON", "");
    C::SortLinesAsc => ("Lines: Sort Lines Ascending", "");
    C::DedupeLines => ("Lines: Remove Duplicate Lines", "");
    C::RemoveEmptyLines => ("Lines: Remove Empty Lines", "");
    C::TrimTrailingWhitespace => ("Lines: Trim Trailing Whitespace", "");
    C::SpellcheckDocument => ("Tools: Spellcheck Active Document", "F7");
    C::ToggleSpellcheck => ("Tools: Toggle OS Spellcheck for Code Files", "");
    C::PrintDocument => ("File: Print Active Document (CUPS / Visual PDF)", "Ctrl+P");
    C::PrintPreview => ("File: Print Preview (Visual PDF)", "");
    C::WorkspaceToggle => ("View: Toggle Workspace Tree Sidebar", "Ctrl+B");
    C::WorkspaceOpenFolder => ("Workspace: Open Folder as Workspace…", "");
    C::WorkspaceRefresh => ("Workspace: Refresh Folder Tree", "");
    C::WorkspaceQuickOpen => ("Workspace: Quick Open File…", "Ctrl+Alt+O");
    C::GoToLine => ("Navigation: Go To Line…", "Ctrl+G");
    C::ToggleFocusMode => ("View: Toggle Focus Mode (Typora)", "F8");
    C::ToggleTypewriterMode => ("View: Toggle Typewriter Mode (Typora)", "F9");
    C::ReopenClosedTab => ("Tab: Reopen Closed Tab", "Ctrl+Shift+T");
    C::ToggleReadOnly => ("File: Toggle Read-Only Mode", "Ctrl+Alt+R");
    C::CopyFilePath => ("File: Copy Active File Path", "");
    C::CloseOtherTabs => ("Tab: Close Other Clean Tabs", "");
    C::CloseTabsToRight => ("Tab: Close Clean Tabs to the Right", "");
    C::ToggleSecretShield => ("View: Toggle Secret Shield (Mask Secrets)", "");
    C::CopyRedacted => ("Edit: Copy Redacted (Mask Secrets)", "");
    C::ToggleSyncScroll => ("View: Toggle Sync Scroll", "");
    C::ClearRecentFiles => ("File: Clear Recent Files", "");
};
/// Scores a single Linux Command Palette entry against a trimmed query and its lowercase form.
pub(crate) fn score_linux_palette_command(
    trimmed: &str,
    q_lower: &str,
    cmd: &LinuxPaletteCommand,
) -> Option<i32> {
    let score_label = fuzzy_score(trimmed, cmd.label);
    let score_combo = (!cmd.shortcut.is_empty())
        .then(|| fuzzy_score(trimmed, &format!("{} {}", cmd.label, cmd.shortcut)))
        .flatten();
    let mut best = score_label.into_iter().chain(score_combo).max()?;
    if cmd.label.to_ascii_lowercase().contains(q_lower) {
        best = best.saturating_add(500);
    }
    Some(best)
}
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
            let best = score_linux_palette_command(trimmed, &q_lower, cmd)?;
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
    filtered: Vec<crate::linux::recent_files_gtk::LinuxPaletteAction>,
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
    gtk.connect(window, "destroy", cb2(on_palette_destroy), state_ptr);
    gtk.connect(
        window,
        "key-press-event",
        cb3(on_palette_key_press),
        state_ptr,
    );
    gtk.connect(entry, "changed", cb2(on_palette_changed), state_ptr);
    gtk.connect(entry, "activate", cb2(on_palette_activate), state_ptr);
    gtk.connect(
        list_box,
        "row-activated",
        cbr(on_palette_row_activated),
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
    let matches =
        crate::linux::recent_files_gtk::filter_palette_actions(query, &app.settings.recent_files);
    if matches.is_empty() {
        let lbl = (app.gtk.gtk_label_new)(cstr("(No matching commands or recent files)").as_ptr());
        (app.gtk.gtk_label_set_xalign)(lbl, 0.0);
        (app.gtk.gtk_list_box_insert)(state.list_box, lbl, -1);
    } else {
        for row in matches {
            let lbl = (app.gtk.gtk_label_new)(cstr(&row.label).as_ptr());
            (app.gtk.gtk_label_set_xalign)(lbl, 0.0);
            (app.gtk.gtk_list_box_insert)(state.list_box, lbl, -1);
            state.filtered.push(row.action);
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
unsafe fn run_action_and_close(
    state_ptr: *mut PaletteState,
    action: crate::linux::recent_files_gtk::LinuxPaletteAction,
) {
    if state_ptr.is_null() {
        return;
    }
    let app_ptr = (*state_ptr).app;
    let window = (*state_ptr).window;
    if app_ptr.is_null() || window.is_null() {
        return;
    }
    // Destroy the palette window via raw pointer (with zero live &PaletteState reference)
    // so on_palette_destroy safely frees Box<PaletteState> before running the action.
    ((*app_ptr).gtk.gtk_widget_destroy)(window);
    match action {
        crate::linux::recent_files_gtk::LinuxPaletteAction::Command(cmd_id) => {
            execute_linux_command(&mut *app_ptr, cmd_id);
        }
        crate::linux::recent_files_gtk::LinuxPaletteAction::OpenRecent(path) => {
            crate::linux::recent_files_gtk::open_recent_file(&mut *app_ptr, &path);
        }
    }
}
unsafe fn execute_linux_command(app: &mut LinuxApp, cmd: LinuxCommandId) {
    use crate::linux::{
        focus_and_goto_gtk as fg, outline_and_bookmarks_gtk as ob, tab_ops_gtk as tab,
        workspace_tree_gtk as ws,
    };
    match cmd {
        C::ToggleOutline => ob::toggle_outline(app),
        C::ToggleBookmark => ob::toggle_bookmark_active(app),
        C::NextBookmark => ob::navigate_bookmark_active(app, true),
        C::PrevBookmark => ob::navigate_bookmark_active(app, false),
        C::ClearBookmarks => ob::clear_bookmarks_active(app),
        C::InvertBookmarks => crate::linux::bookmark_ops_gtk::run_bookmark_op_active(
            app,
            crate::linux::bookmark_ops_gtk::BookmarkBulkOp::Invert,
        ),
        C::CopyBookmarkedLines => crate::linux::bookmark_ops_gtk::run_bookmark_op_active(
            app,
            crate::linux::bookmark_ops_gtk::BookmarkBulkOp::CopyBookmarked,
        ),
        C::CutBookmarkedLines => crate::linux::bookmark_ops_gtk::run_bookmark_op_active(
            app,
            crate::linux::bookmark_ops_gtk::BookmarkBulkOp::CutBookmarked,
        ),
        C::DeleteBookmarkedLines => crate::linux::bookmark_ops_gtk::run_bookmark_op_active(
            app,
            crate::linux::bookmark_ops_gtk::BookmarkBulkOp::DeleteBookmarked,
        ),
        C::DeleteUnbookmarkedLines => crate::linux::bookmark_ops_gtk::run_bookmark_op_active(
            app,
            crate::linux::bookmark_ops_gtk::BookmarkBulkOp::DeleteUnbookmarked,
        ),
        C::CycleEncoding => ob::cycle_encoding_active(app),
        C::CycleLineEnding => ob::cycle_line_ending_active(app),
        C::ToggleWordWrap => actions::toggle_word_wrap(app),
        C::CycleTheme => actions::cycle_theme(app),
        C::CycleViewMode => {
            let next = match app.mode {
                ReaderMode::Split => ReaderMode::Reader,
                ReaderMode::Reader => ReaderMode::Source,
                ReaderMode::Source => ReaderMode::Split,
            };
            crate::linux::settings_io_gtk::apply_user_mode(app, next);
        }
        C::FindInFiles => find_in_files_dialog::open_dialog(app),
        C::ExportHtml => export_ui::export_active_tab(app, export_ui::ExportKind::Html),
        C::ExportPdf => export_ui::export_active_tab(app, export_ui::ExportKind::Pdf),
        C::NewTab => app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf),
        C::SaveAs => app.save_active(true),
        C::SaveAll => crate::linux::workflow_ops_gtk::save_all_tabs(app),
        C::ToggleFold => fold_gutter_gtk::toggle_fold_at_cursor(app),
        C::FoldAll => crate::linux::workflow_ops_gtk::fold_all_active(app),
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
        C::CleanAiOutput => crate::linux::agent_tools_gtk::clean_ai_output_active(app),
        C::PasteClean => crate::linux::agent_tools_gtk::paste_clean_active(app),
        C::InsertTimeDate => crate::linux::workflow_ops_gtk::insert_time_date_active(app),
        C::FormatJson => crate::linux::json_fmt_gtk::run_json_action_active(
            app,
            crate::linux::json_fmt_gtk::JsonTransformKind::Pretty,
        ),
        C::MinifyJson => crate::linux::json_fmt_gtk::run_json_action_active(
            app,
            crate::linux::json_fmt_gtk::JsonTransformKind::Minify,
        ),
        C::ValidateJson => crate::linux::json_fmt_gtk::run_json_action_active(
            app,
            crate::linux::json_fmt_gtk::JsonTransformKind::Validate,
        ),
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
        C::WorkspaceToggle => ws::toggle_workspace_tree(app),
        C::WorkspaceOpenFolder => ws::open_workspace_folder_dialog(app),
        C::WorkspaceRefresh => ws::refresh_workspace(app),
        C::WorkspaceQuickOpen => ws::open_quick_open_dialog(app),
        C::GoToLine => fg::open_goto_line_dialog(app),
        C::ToggleFocusMode => fg::toggle_focus_mode(app),
        C::ToggleTypewriterMode => fg::toggle_typewriter_mode(app),
        C::ReopenClosedTab => tab::reopen_closed_tab(app),
        C::ToggleReadOnly => tab::toggle_read_only_active(app),
        C::CopyFilePath => tab::copy_active_tab_path(app),
        C::CloseOtherTabs => tab::close_other_tabs(app),
        C::CloseTabsToRight => tab::close_tabs_to_right(app),
        C::ToggleSecretShield => crate::linux::secret_shield_gtk::toggle_secret_shield(app),
        C::CopyRedacted => crate::linux::secret_shield_gtk::copy_redacted_active_tab(app),
        C::ToggleSyncScroll => crate::linux::sync_scroll_gtk::toggle_sync_scroll(app),
        C::ClearRecentFiles => crate::linux::recent_files_gtk::clear_recent_files(app),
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
    if let Some(action) = (&*s).filtered.get(idx).cloned() {
        run_action_and_close(s, action);
    }
}
unsafe extern "C" fn on_palette_row_activated(_lb: GPointer, row: GPointer, data: GPointer) {
    let s = data as *mut PaletteState;
    if row.is_null() || s.is_null() {
        return;
    }
    let idx = ((*(*s).app).gtk.gtk_list_box_row_get_index)(row);
    if let Some(action) = usize::try_from(idx)
        .ok()
        .and_then(|i| (&*s).filtered.get(i).cloned())
    {
        run_action_and_close(s, action);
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
            LinuxCommandId::ToggleSecretShield,
            LinuxCommandId::CopyRedacted,
            LinuxCommandId::ToggleSyncScroll,
            LinuxCommandId::ClearRecentFiles,
            LinuxCommandId::CleanAiOutput,
            LinuxCommandId::PasteClean,
            LinuxCommandId::InsertTimeDate,
            LinuxCommandId::SaveAll,
            LinuxCommandId::FoldAll,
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
            ("secret shield", C::ToggleSecretShield),
            ("copy redacted", C::CopyRedacted),
            ("sync scroll", C::ToggleSyncScroll),
            ("clear recent", C::ClearRecentFiles),
            ("clean ai", C::CleanAiOutput),
            ("paste clean", C::PasteClean),
            ("time/date", C::InsertTimeDate),
            ("save all", C::SaveAll),
            ("fold all", C::FoldAll),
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
