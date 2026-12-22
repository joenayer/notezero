//! Win32 dispatchers for Notepad++ line/case operations, Typora Markdown formatting,
//! Read-Only mode, and tab right-click context menus (`Close Others`, `Copy Path`, `Open Folder`).

use windows_sys::Win32::Foundation::{HWND, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_SETREADONLY};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, SendMessageW, TrackPopupMenuEx, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, SW_SHOW, TPM_LEFTALIGN, TPM_LEFTBUTTON, TPM_RETURNCMD, TPM_TOPALIGN,
};

use notezero::core::search::{replace_all_mode, replace_first_mode};
use notezero::core::settings::ReaderMode;
use notezero::core::text_ops::{
    convert_case, duplicate_line_or_selection, move_lines_down, move_lines_up,
    remove_duplicate_lines, remove_empty_lines, sort_lines, trim_trailing_whitespace,
    wrap_markdown, TextCase,
};

use crate::win32::app::{AppState, StatusNotice, LARGE_FILE_THRESHOLD};
use crate::win32::commands_file::copy_text_to_clipboard;
use crate::win32::dialogs::portable_data_dir;
use crate::win32::large_file::utf16_offset_to_utf8_mode;
use crate::win32::parity_features::mark_content_edited;
use crate::win32::{
    to_wide, IDM_FILE_CLOSE_OTHERS, IDM_FILE_CLOSE_RIGHT, IDM_FILE_CLOSE_TAB, IDM_FILE_COPY_PATH,
    IDM_FILE_MOVE_TAB_NEW_WINDOW, IDM_FILE_OPEN_FOLDER,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextAction {
    DuplicateLine,
    MoveLineUp,
    MoveLineDown,
    SortAsc,
    SortDesc,
    DedupeLines,
    TrimTrailing,
    RemoveEmptyLines,
    CaseUpper,
    CaseLower,
    CaseTitle,
    MdBold,
    MdItalic,
    MdCode,
}

pub(crate) fn editor_selection_utf8(app: &mut AppState) -> (usize, usize) {
    if app.editor.is_null() {
        let cur = app.tab().cursor_byte.min(app.tab().text.len());
        return (cur, cur);
    }
    let mut start_u16: u32 = 0;
    let mut end_u16: u32 = 0;
    unsafe {
        SendMessageW(
            app.editor,
            EM_GETSEL,
            (&mut start_u16 as *mut u32) as WPARAM,
            (&mut end_u16 as *mut u32) as isize,
        );
    }
    let s = utf16_offset_to_utf8_mode(&app.tab().text, start_u16 as usize, app.is_richedit);
    let e = utf16_offset_to_utf8_mode(&app.tab().text, end_u16 as usize, app.is_richedit);
    (s.min(e), s.max(e))
}

pub(crate) fn reject_if_read_only(app: &mut AppState) -> bool {
    if app.tab().read_only {
        app.status_notice = Some(StatusNotice::warn("Read-only document — Save As to edit."));
        app.invalidate();
        return true;
    }
    false
}

pub(crate) fn run_replace_next_guarded(app: &mut AppState) {
    if reject_if_read_only(app) {
        return;
    }
    app.sync_from_editor();
    let query = app.find_bar.query();
    let rep = app.find_bar.replacement();
    let opts = app.find_bar.options();
    let mode = app.find_bar.mode();
    if query.is_empty() {
        return;
    }
    let text = app.tab().text.clone();
    if let Some((updated, next_pos)) =
        replace_first_mode(&text, &query, &rep, app.tab().cursor_byte, opts, mode)
    {
        let parse_now = app.settings.reader_mode != ReaderMode::Source;
        let tab = app.tab_mut();
        let _ = tab.undo.record_transition(&text, updated.clone());
        tab.text = updated;
        tab.dirty = true;
        tab.cursor_byte = next_pos;
        tab.reparse(parse_now);
        app.load_active_tab_into_editor();
        app.set_editor_selection(next_pos, next_pos);
        crate::win32::find_bar::refresh_badge(app);
        app.invalidate();
    }
}

pub(crate) fn run_replace_all_guarded(app: &mut AppState) {
    if reject_if_read_only(app) {
        return;
    }
    app.sync_from_editor();
    let query = app.find_bar.query();
    let rep = app.find_bar.replacement();
    let opts = app.find_bar.options();
    let mode = app.find_bar.mode();
    if query.is_empty() {
        return;
    }
    let (updated, count) = replace_all_mode(&app.tab().text, &query, &rep, opts, mode);
    crate::win32::macro_ui::record_macro_step(
        app,
        notezero::core::macros::MacroStep::ReplaceAll {
            query,
            replacement: rep,
            case_sensitive: opts.case_sensitive,
            whole_word: opts.whole_word,
            mode,
        },
    );
    if count > 0 {
        let parse_now = app.settings.reader_mode != ReaderMode::Source;
        let tab = app.tab_mut();
        let before = std::mem::replace(&mut tab.text, updated.clone());
        tab.dirty = true;
        let _ = tab.undo.record_transition(&before, updated);
        tab.reparse(parse_now);
        app.load_active_tab_into_editor();
    }
    crate::win32::find_bar::refresh_badge(app);
    app.invalidate();
}

pub(crate) fn run_text_action(app: &mut AppState, action: TextAction) {
    if reject_if_read_only(app) {
        return;
    }
    app.sync_from_editor();
    let (sel_start, sel_end) = editor_selection_utf8(app);
    let text = app.tab().text.clone();
    let mut notice: Option<StatusNotice> = None;

    let res = match action {
        TextAction::DuplicateLine => duplicate_line_or_selection(&text, sel_start, sel_end),
        TextAction::MoveLineUp => move_lines_up(&text, sel_start, sel_end),
        TextAction::MoveLineDown => move_lines_down(&text, sel_start, sel_end),
        TextAction::SortAsc => {
            let r = sort_lines(&text, sel_start, sel_end, false);
            if r.changed {
                notice = Some(StatusNotice::info("Sorted lines (A–Z)"));
            }
            r
        }
        TextAction::SortDesc => {
            let r = sort_lines(&text, sel_start, sel_end, true);
            if r.changed {
                notice = Some(StatusNotice::info("Sorted lines (Z–A)"));
            }
            r
        }
        TextAction::DedupeLines => {
            let (r, removed) = remove_duplicate_lines(&text, sel_start, sel_end);
            notice = Some(if removed > 0 {
                StatusNotice::info(format!("Removed {removed} duplicate line(s)"))
            } else {
                StatusNotice::info("No duplicate lines found")
            });
            r
        }
        TextAction::TrimTrailing => {
            let (updated, count) = trim_trailing_whitespace(&text);
            notice = Some(if count > 0 {
                StatusNotice::info(format!("Trimmed trailing whitespace on {count} line(s)"))
            } else {
                StatusNotice::info("No trailing whitespace found")
            });
            notezero::core::text_ops::TextEditResult {
                changed: count > 0,
                sel_start: sel_start.min(updated.len()),
                sel_end: sel_end.min(updated.len()),
                text: updated,
            }
        }
        TextAction::RemoveEmptyLines => {
            let (r, removed) = remove_empty_lines(&text, sel_start, sel_end);
            notice = Some(if removed > 0 {
                StatusNotice::info(format!("Removed {removed} empty line(s)"))
            } else {
                StatusNotice::info("No empty lines found")
            });
            r
        }
        TextAction::CaseUpper => convert_case(&text, sel_start, sel_end, TextCase::Upper),
        TextAction::CaseLower => convert_case(&text, sel_start, sel_end, TextCase::Lower),
        TextAction::CaseTitle => convert_case(&text, sel_start, sel_end, TextCase::Title),
        TextAction::MdBold => wrap_markdown(&text, sel_start, sel_end, "**", "**"),
        TextAction::MdItalic => wrap_markdown(&text, sel_start, sel_end, "*", "*"),
        TextAction::MdCode => wrap_markdown(&text, sel_start, sel_end, "`", "`"),
    };

    if !res.changed {
        if let Some(n) = notice {
            app.status_notice = Some(n);
            app.invalidate();
        }
        return;
    }

    let parse_now = app.settings.reader_mode != ReaderMode::Source;
    let tab = app.tab_mut();
    tab.text = res.text.clone();
    tab.dirty = true;
    if tab.text.len() <= LARGE_FILE_THRESHOLD {
        tab.undo.push(res.text);
    }
    tab.cursor_byte = res.sel_start;
    tab.reparse(parse_now);
    mark_content_edited(app);
    if let Some(step) = macro_step_for_action(action) {
        crate::win32::macro_ui::record_macro_step(app, step);
    }
    app.load_active_tab_into_editor();
    app.set_editor_selection(res.sel_start, res.sel_end);
    app.status_notice = notice;
    app.invalidate();
}

fn macro_step_for_action(action: TextAction) -> Option<notezero::core::macros::MacroStep> {
    use notezero::core::macros::{MacroLineOp, MacroStep};
    match action {
        TextAction::SortAsc => Some(MacroStep::LineOp(MacroLineOp::SortAsc)),
        TextAction::SortDesc => Some(MacroStep::LineOp(MacroLineOp::SortDesc)),
        TextAction::DedupeLines => Some(MacroStep::LineOp(MacroLineOp::Dedupe)),
        TextAction::TrimTrailing => Some(MacroStep::LineOp(MacroLineOp::TrimTrailing)),
        TextAction::RemoveEmptyLines => Some(MacroStep::LineOp(MacroLineOp::RemoveEmpty)),
        TextAction::CaseUpper => Some(MacroStep::CaseConvert(TextCase::Upper)),
        TextAction::CaseLower => Some(MacroStep::CaseConvert(TextCase::Lower)),
        TextAction::CaseTitle => Some(MacroStep::CaseConvert(TextCase::Title)),
        _ => None,
    }
}

pub(crate) fn toggle_read_only(app: &mut AppState) {
    let next = !app.tab().read_only;
    app.tab_mut().read_only = next;
    if !app.editor.is_null() {
        unsafe {
            SendMessageW(app.editor, EM_SETREADONLY, usize::from(next), 0);
        }
    }
    app.status_notice = Some(StatusNotice::info(if next {
        "Read-Only mode enabled"
    } else {
        "Read-Only mode disabled"
    }));
    app.refresh_menus();
    app.invalidate();
}

pub(crate) fn copy_tab_path(app: &mut AppState, idx: usize) {
    let Some(path) = app.tabs.get(idx).and_then(|t| t.path.clone()) else {
        app.status_notice = Some(StatusNotice::warn("Untitled tab has no file path"));
        app.invalidate();
        return;
    };
    if copy_text_to_clipboard(app.hwnd, &path) {
        app.status_notice = Some(StatusNotice::info("Copied file path"));
    } else {
        app.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
    }
    app.invalidate();
}

pub(crate) fn open_tab_folder(app: &mut AppState, idx: usize) {
    let Some(path) = app.tabs.get(idx).and_then(|t| t.path.clone()) else {
        app.status_notice = Some(StatusNotice::warn("Untitled tab has no folder"));
        app.invalidate();
        return;
    };
    let verb = to_wide("open");
    let exe = to_wide("explorer.exe");
    let args = to_wide(&format!("/select,\"{path}\""));
    unsafe {
        ShellExecuteW(
            app.hwnd,
            verb.as_ptr(),
            exe.as_ptr(),
            args.as_ptr(),
            std::ptr::null(),
            SW_SHOW,
        );
    }
}

pub(crate) fn close_other_tabs(app: &mut AppState, keep_idx: usize) {
    if keep_idx >= app.tabs.len() {
        return;
    }
    for i in (0..app.tabs.len()).rev() {
        if i != keep_idx && !app.close_tab(i) {
            break;
        }
    }
}

pub(crate) fn close_tabs_to_right(app: &mut AppState, idx: usize) {
    if idx + 1 >= app.tabs.len() {
        return;
    }
    for i in (idx + 1..app.tabs.len()).rev() {
        if !app.close_tab(i) {
            break;
        }
    }
}

pub(crate) fn spawn_self_window(hwnd: HWND, path: Option<&str>) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut params = String::from("--new-window");
    if portable_data_dir().is_some() {
        params.push_str(" --portable");
    }
    if let Some(p) = path {
        params.push_str(" \"");
        params.push_str(&p.replace('"', "\\\""));
        params.push('"');
    }
    let op = to_wide("open");
    let exe_w = to_wide(&exe.to_string_lossy());
    let params_w = to_wide(&params);
    let rc = unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            hwnd,
            op.as_ptr(),
            exe_w.as_ptr(),
            params_w.as_ptr(),
            std::ptr::null(),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        )
    };
    (rc as isize) > 32
}

pub(crate) fn open_tab_in_new_window(app: &mut AppState, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    let path = tab.path.clone();
    let is_clean_detachable = path.is_some() && !tab.dirty && app.tabs.len() > 1;
    if spawn_self_window(app.hwnd, path.as_deref()) {
        if is_clean_detachable {
            app.close_tab(idx);
        } else {
            app.status_notice = Some(StatusNotice::info("Opened tab in a new window"));
            app.invalidate();
        }
    }
}

pub(crate) fn show_tab_context_menu(app: &mut AppState, idx: usize, x: i32, y: i32) {
    if idx >= app.tabs.len() {
        return;
    }
    let has_path = app.tabs[idx].path.is_some();
    let has_others = app.tabs.len() > 1;
    let has_right = idx + 1 < app.tabs.len();

    let mut pt = POINT { x, y };
    unsafe {
        ClientToScreen(app.hwnd, &mut pt);
        let menu = CreatePopupMenu();
        let add = |id: usize, label: &str, enabled: bool| {
            let w = to_wide(label);
            let flags = MF_STRING | if enabled { 0 } else { MF_GRAYED };
            AppendMenuW(menu, flags, id, w.as_ptr());
        };
        add(IDM_FILE_MOVE_TAB_NEW_WINDOW, "Move Tab to New Window", true);
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        add(IDM_FILE_CLOSE_TAB, "Close Tab", true);
        add(IDM_FILE_CLOSE_OTHERS, "Close Other Tabs", has_others);
        add(IDM_FILE_CLOSE_RIGHT, "Close Tabs to the Right", has_right);
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        add(IDM_FILE_COPY_PATH, "Copy File Path", has_path);
        add(IDM_FILE_OPEN_FOLDER, "Open Containing Folder", has_path);

        let cmd = TrackPopupMenuEx(
            menu,
            TPM_LEFTALIGN | TPM_TOPALIGN | TPM_LEFTBUTTON | TPM_RETURNCMD,
            pt.x,
            pt.y,
            app.hwnd,
            std::ptr::null(),
        ) as usize;
        DestroyMenu(menu);

        match cmd {
            IDM_FILE_MOVE_TAB_NEW_WINDOW => open_tab_in_new_window(app, idx),
            IDM_FILE_CLOSE_TAB => {
                app.close_tab(idx);
            }
            IDM_FILE_CLOSE_OTHERS => close_other_tabs(app, idx),
            IDM_FILE_CLOSE_RIGHT => close_tabs_to_right(app, idx),
            IDM_FILE_COPY_PATH => copy_tab_path(app, idx),
            IDM_FILE_OPEN_FOLDER => open_tab_folder(app, idx),
            _ => {}
        }
    }
}
