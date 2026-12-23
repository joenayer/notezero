//! Win32 UI integration for interactive Multi-Cursor & Column Block Editing
//! (`Alt+Shift+Arrows`, `Ctrl+Alt+Click`, live typing/Backspace/Delete/Esc, `Alt+Shift+C/V`).

use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::Controls::{
    EM_CHARFROMPOS, EM_GETFIRSTVISIBLELINE, EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINESCROLL,
    EM_SCROLLCARET, EM_SETSEL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT,
    VK_MENU, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetParent, GetPropW, RemovePropW, SendMessageW, SetPropW, WM_APP, WM_CHAR, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_NCDESTROY,
};

use notezero::core::code_fold::visible_source_line_map;
use notezero::core::multi_cursor::{caret_to_byte_offset, word_at_caret, Caret, McEditKind};
use notezero::core::settings::ReaderMode;

use crate::win32::app::{AppState, StatusNotice, LARGE_FILE_THRESHOLD};
use crate::win32::commands_file::{copy_text_to_clipboard, read_text_from_clipboard};
use crate::win32::parity_features::mark_content_edited;
use crate::win32::text_actions::editor_selection_utf8;
use crate::win32::{
    IDM_MC_ADD_ABOVE, IDM_MC_ADD_BELOW, IDM_MC_CLEAR, IDM_MC_COL_LEFT, IDM_MC_COL_RIGHT,
    IDM_MC_COPY_COLUMN, IDM_MC_PASTE_COLUMN, IDM_MC_SELECT_ALL_OCCURRENCES,
};

pub(crate) const WM_APP_MULTI_CURSOR: u32 = WM_APP + 44;

const MC_CHAR: usize = 1;
const MC_BACKSPACE: usize = 2;
const MC_DELETE: usize = 3;
const MC_CLEAR: usize = 4;
const MC_MOVE_LEFT: usize = 5;
const MC_MOVE_RIGHT: usize = 6;
const MC_CTRL_ALT_CLICK: usize = 7;

const PROP_MC_ACTIVE: [u16; 7] = [78, 90, 77, 67, 65, 99, 0];

/// Syncs `PROP_MC_ACTIVE` on the editor HWND so subclass interception is O(1) when single-caret.
pub(crate) fn sync_editor_mc_prop(app: &AppState) {
    if app.editor.is_null() {
        return;
    }
    unsafe {
        if app.parity.multi_cursor.is_multi() {
            SetPropW(app.editor, PROP_MC_ACTIVE.as_ptr(), 1usize as HANDLE);
        } else {
            RemovePropW(app.editor, PROP_MC_ACTIVE.as_ptr());
        }
    }
}

/// Editor subclass hook for interactive multi-cursor typing, Backspace/Delete/Esc/Arrows, and
/// `Ctrl+Alt+Click` caret toggling.
pub(crate) unsafe fn handle_subclass_mc_msg(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> bool {
    if msg == WM_NCDESTROY {
        RemovePropW(hwnd, PROP_MC_ACTIVE.as_ptr());
        return false;
    }
    let parent = GetParent(hwnd);
    if parent.is_null() {
        return false;
    }
    let active = !GetPropW(hwnd, PROP_MC_ACTIVE.as_ptr()).is_null();
    if msg == WM_LBUTTONDOWN {
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        let alt = GetKeyState(VK_MENU as i32) < 0;
        if ctrl && alt {
            SendMessageW(parent, WM_APP_MULTI_CURSOR, MC_CTRL_ALT_CLICK, lparam);
            return true;
        }
        if active {
            SendMessageW(parent, WM_APP_MULTI_CURSOR, MC_CLEAR, 0);
        }
        return false;
    }
    if !active {
        return false;
    }
    if msg == WM_KEYDOWN {
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        let alt = GetKeyState(VK_MENU as i32) < 0;
        let shift = GetKeyState(VK_SHIFT as i32) < 0;
        let code = match wparam as u16 {
            VK_BACK if !ctrl && !alt => MC_BACKSPACE,
            VK_DELETE if !ctrl && !alt => MC_DELETE,
            VK_ESCAPE => MC_CLEAR,
            VK_LEFT if !ctrl && !alt && !shift => MC_MOVE_LEFT,
            VK_RIGHT if !ctrl && !alt && !shift => MC_MOVE_RIGHT,
            _ => 0,
        };
        if code != 0 {
            SendMessageW(parent, WM_APP_MULTI_CURSOR, code, 0);
            return true;
        }
        let vk = wparam as u16;
        let is_nav_or_enter =
            matches!(vk, VK_RETURN | VK_UP | VK_DOWN | VK_HOME | VK_END) && !(alt && shift);
        if is_nav_or_enter || (ctrl && !alt) {
            SendMessageW(parent, WM_APP_MULTI_CURSOR, MC_CLEAR, 0);
            return false;
        }
    }
    if msg == WM_CHAR {
        if wparam == 0x08 || wparam == 0x1B {
            return true;
        }
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        let alt = GetKeyState(VK_MENU as i32) < 0;
        if !ctrl && !alt && (wparam >= 0x20 || wparam == b'\t' as usize) {
            SendMessageW(parent, WM_APP_MULTI_CURSOR, MC_CHAR, wparam as LPARAM);
            return true;
        }
    }
    false
}

/// Dispatches all `IDM_MC_*` menu and accelerator commands.
pub(crate) fn handle_multicursor_cmd(app: &mut AppState, cmd_id: usize) {
    match cmd_id {
        IDM_MC_ADD_BELOW => add_caret_vertical(app, true),
        IDM_MC_ADD_ABOVE => add_caret_vertical(app, false),
        IDM_MC_COL_RIGHT => extend_column_ui(app, 1),
        IDM_MC_COL_LEFT => extend_column_ui(app, -1),
        IDM_MC_SELECT_ALL_OCCURRENCES => select_all_occurrences_ui(app),
        IDM_MC_COPY_COLUMN => copy_column_block_ui(app),
        IDM_MC_PASTE_COLUMN => paste_column_block_ui(app),
        IDM_MC_CLEAR => clear_multicursor_ui(app),
        _ => {}
    }
}

fn map_visible_line_to_source(app: &AppState, vis_line: usize) -> usize {
    let tab = app.tab();
    if tab.fold.collapsed_lines().is_empty() {
        return vis_line;
    }
    let cache = tab.fold_cache.borrow();
    let vis_map = visible_source_line_map(&tab.text, &cache.regions, &tab.fold);
    vis_map.get(vis_line).copied().unwrap_or(vis_line)
}

fn ensure_primary_caret(app: &mut AppState) {
    let was_folded = !app.tab().fold.collapsed_lines().is_empty();
    let mapped_primary = if !app.parity.multi_cursor.is_multi() {
        let vis_line = app.tab().cursor_line.saturating_sub(1);
        let src_line = map_visible_line_to_source(app, vis_line);
        Some(Caret {
            line: src_line,
            col: app.tab().cursor_col.saturating_sub(1),
        })
    } else {
        None
    };
    if was_folded {
        app.tab_mut().fold.unfold_all();
        app.load_active_tab_into_editor();
    }
    if let Some(primary) = mapped_primary {
        app.parity.multi_cursor.set_primary(primary);
        if was_folded {
            position_primary_caret_in_editor(app);
        }
    }
}

fn byte_to_editor_u16(app: &AppState, byte_off: usize) -> usize {
    let text = &app.tab().text;
    let mut end = byte_off.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let prefix = &text[..end];
    if app.is_richedit {
        prefix.encode_utf16().count()
    } else {
        prefix
            .chars()
            .map(|c| if c == '\n' { 2 } else { c.len_utf16() })
            .sum()
    }
}

fn position_primary_caret_in_editor(app: &AppState) {
    if app.editor.is_null() {
        return;
    }
    if let Some(&sp) = app.parity.multi_cursor.spans().first() {
        let sb = caret_to_byte_offset(
            &app.tab().text,
            Caret {
                line: sp.line,
                col: sp.start_col,
            },
        );
        let eb = caret_to_byte_offset(
            &app.tab().text,
            Caret {
                line: sp.line,
                col: sp.end_col,
            },
        );
        let s_u16 = byte_to_editor_u16(app, sb);
        let e_u16 = byte_to_editor_u16(app, eb);
        unsafe {
            SendMessageW(app.editor, EM_SETSEL, s_u16 as WPARAM, e_u16 as LPARAM);
            SendMessageW(app.editor, EM_SCROLLCARET, 0, 0);
        }
        return;
    }
    let Some(&primary) = app.parity.multi_cursor.carets().first() else {
        return;
    };
    let byte_off = caret_to_byte_offset(&app.tab().text, primary);
    let u16_pos = byte_to_editor_u16(app, byte_off);
    unsafe {
        SendMessageW(app.editor, EM_SETSEL, u16_pos as WPARAM, u16_pos as LPARAM);
        SendMessageW(app.editor, EM_SCROLLCARET, 0, 0);
    }
}

fn apply_mc_text_update(app: &mut AppState, updated: String, edit_kind: Option<McEditKind>) {
    if updated != app.tab().text {
        let first_vis = if app.editor.is_null() {
            0
        } else {
            unsafe { SendMessageW(app.editor, EM_GETFIRSTVISIBLELINE, 0, 0) as isize }
        };
        let coalesce = app.parity.multi_cursor.begin_undo_step(edit_kind);
        let parse_now = app.settings.reader_mode != ReaderMode::Source;
        let tab = app.tab_mut();
        let before = std::mem::replace(&mut tab.text, updated);
        if tab.text.len() <= LARGE_FILE_THRESHOLD {
            if coalesce {
                tab.undo.push_coalesced(tab.text.clone(), true);
            } else {
                tab.undo.record_transition(&before, tab.text.clone());
            }
        }
        tab.dirty = true;
        tab.reparse(parse_now);
        app.load_active_tab_into_editor();
        if !app.editor.is_null() && first_vis > 0 {
            unsafe {
                let cur_vis = SendMessageW(app.editor, EM_GETFIRSTVISIBLELINE, 0, 0) as isize;
                let delta = first_vis - cur_vis;
                if delta != 0 {
                    SendMessageW(app.editor, EM_LINESCROLL, 0, delta as LPARAM);
                }
            }
        }
        mark_content_edited(app);
    }
    if let Some(&primary) = app.parity.multi_cursor.carets().first() {
        let tab = app.tab_mut();
        tab.cursor_line = primary.line + 1;
        tab.cursor_col = primary.col + 1;
    }
    position_primary_caret_in_editor(app);
    sync_editor_mc_prop(app);
    if let Some(summary) = app.parity.multi_cursor.status_summary() {
        app.status_notice = Some(StatusNotice::info(format!(
            "Multi-cursor: {summary} (type/Bksp/Del, Esc to exit)"
        )));
    }
    app.invalidate();
}

/// Handles `WM_APP_MULTI_CURSOR` interactive editing messages from the subclassed editor.
pub(crate) fn handle_multicursor_app_msg(
    app: &mut AppState,
    code: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == MC_CLEAR {
        clear_multicursor_ui(app);
        return 1;
    }
    if code == MC_CTRL_ALT_CLICK {
        toggle_caret_at_client_pos(app, lparam);
        return 1;
    }
    if !app.parity.multi_cursor.is_multi() {
        sync_editor_mc_prop(app);
        return 0;
    }
    if matches!(code, MC_CHAR | MC_BACKSPACE | MC_DELETE) && app.tab().read_only {
        app.notify_str("Document is read-only", true);
        return 1;
    }
    app.sync_from_editor();
    match code {
        MC_CHAR => {
            if let Some(ch) = char::from_u32(lparam as u32) {
                let mut buf = [0u8; 4];
                let s = ch.encode_utf8(&mut buf);
                let updated = app
                    .parity
                    .multi_cursor
                    .apply_replace_or_insert(&app.tabs[app.active].text, s);
                apply_mc_text_update(app, updated, Some(McEditKind::Insert));
            }
        }
        MC_BACKSPACE => {
            let updated = app
                .parity
                .multi_cursor
                .apply_backspace_or_rect(&app.tabs[app.active].text);
            apply_mc_text_update(app, updated, Some(McEditKind::Backspace));
        }
        MC_DELETE => {
            let updated = app
                .parity
                .multi_cursor
                .apply_delete_or_rect(&app.tabs[app.active].text);
            apply_mc_text_update(app, updated, Some(McEditKind::Delete));
        }
        MC_MOVE_LEFT | MC_MOVE_RIGHT => {
            let delta = if code == MC_MOVE_RIGHT { 1 } else { -1 };
            app.parity
                .multi_cursor
                .move_carets_horizontal(&app.tabs[app.active].text, delta);
            if let Some(&primary) = app.parity.multi_cursor.carets().first() {
                let tab = app.tab_mut();
                tab.cursor_line = primary.line.saturating_add(1);
                tab.cursor_col = primary.col.saturating_add(1);
            }
            position_primary_caret_in_editor(app);
            sync_editor_mc_prop(app);
            app.invalidate();
        }
        _ => {}
    }
    1
}

fn toggle_caret_at_client_pos(app: &mut AppState, lparam: LPARAM) {
    if app.editor.is_null() {
        return;
    }
    app.sync_from_editor();
    let x = (lparam & 0xFFFF) as i16 as i32;
    let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
    let char_idx = unsafe {
        if app.is_richedit {
            let pt = POINT { x, y };
            SendMessageW(
                app.editor,
                EM_CHARFROMPOS,
                0,
                (&pt as *const POINT) as LPARAM,
            ) as isize
        } else {
            let raw = SendMessageW(app.editor, EM_CHARFROMPOS, 0, lparam) as isize;
            if raw == -1 {
                -1
            } else {
                raw & 0xFFFF
            }
        }
    };
    if char_idx < 0 {
        return;
    }
    let vis_line =
        unsafe { SendMessageW(app.editor, EM_LINEFROMCHAR, char_idx as WPARAM, 0) } as usize;
    let line_start =
        unsafe { SendMessageW(app.editor, EM_LINEINDEX, vis_line as WPARAM, 0) }.max(0) as usize;
    let col = (char_idx as usize).saturating_sub(line_start);
    let src_line = map_visible_line_to_source(app, vis_line);
    ensure_primary_caret(app);
    app.parity.multi_cursor.toggle_caret(Caret {
        line: src_line,
        col,
    });
    sync_editor_mc_prop(app);
    if let Some(summary) = app.parity.multi_cursor.status_summary() {
        app.status_notice = Some(StatusNotice::info(format!(
            "Multi-cursor: {summary} (Ctrl+Alt+Click to toggle, Esc to exit)"
        )));
    } else {
        app.status_notice = Some(StatusNotice::info("Multi-cursor cleared"));
    }
    app.invalidate();
}

/// Adds a vertical caret below (`down = true`) or above (`down = false`) the active caret block.
pub(crate) fn add_caret_vertical(app: &mut AppState, down: bool) {
    app.sync_from_editor();
    ensure_primary_caret(app);
    let added = if down {
        app.parity
            .multi_cursor
            .add_caret_below(&app.tabs[app.active].text)
    } else {
        app.parity
            .multi_cursor
            .add_caret_above(&app.tabs[app.active].text)
    };
    sync_editor_mc_prop(app);
    let count = app.parity.multi_cursor.caret_count();
    app.status_notice = Some(if added {
        StatusNotice::info(format!(
            "Multi-cursor: {count} carets (type/Bksp/Del, Alt+Shift+Arrows, Esc to exit)"
        ))
    } else {
        StatusNotice::warn(format!("Multi-cursor: {count} carets (at document edge)"))
    });
    app.invalidate();
}

/// Extends or shrinks rectangular column selection horizontally (`Alt+Shift+Right/Left`).
pub(crate) fn extend_column_ui(app: &mut AppState, delta: isize) {
    app.sync_from_editor();
    ensure_primary_caret(app);
    app.parity.multi_cursor.extend_column_horizontal(delta);
    sync_editor_mc_prop(app);
    if let Some(summary) = app.parity.multi_cursor.status_summary() {
        app.status_notice = Some(StatusNotice::info(format!(
            "Column select: {summary} (type/Bksp/Del/Alt+Shift+C/V, Esc to exit)"
        )));
    }
    app.invalidate();
}

/// Selects all occurrences of the current selection (or word under caret) with multi-carets (`Alt+F3`).
pub(crate) fn select_all_occurrences_ui(app: &mut AppState) {
    app.sync_from_editor();
    let was_folded = !app.tab().fold.collapsed_lines().is_empty();
    let sel_query = if !was_folded {
        let (s, e) = editor_selection_utf8(app);
        (s < e)
            .then(|| app.tab().text.get(s..e).map(str::to_owned))
            .flatten()
    } else {
        None
    };
    ensure_primary_caret(app);
    let primary = app
        .parity
        .multi_cursor
        .carets()
        .first()
        .copied()
        .unwrap_or_default();
    let query = sel_query
        .filter(|q| !q.is_empty())
        .or_else(|| word_at_caret(&app.tab().text, primary).map(str::to_owned));
    let Some(q) = query else {
        app.notify_str("Place caret on a word or select text first (Alt+F3)", true);
        return;
    };
    let count = app
        .parity
        .multi_cursor
        .select_all_occurrences(&app.tabs[app.active].text, &q);
    if let Some(first) = app.parity.multi_cursor.carets().first().copied() {
        app.tabs[app.active].cursor_line = first.line.saturating_add(1);
        app.tabs[app.active].cursor_col = first.col.saturating_add(1);
    }
    position_primary_caret_in_editor(app);
    sync_editor_mc_prop(app);
    if count > 1 {
        let msg = if !app.parity.multi_cursor.spans().is_empty() {
            format!(
                "Multi-cursor: {count}x '{q}' selected (type to replace, Bksp/Del to clear, Esc to exit)"
            )
        } else {
            format!("Multi-cursor: {count} carets at end of '{q}' (type/Bksp/Del, Esc to exit)")
        };
        app.notify_owned(msg, false);
    } else if count == 1 {
        app.notify_owned(format!("Only 1 occurrence of '{q}'"), false);
    } else {
        app.notify_owned(format!("No occurrences of '{q}'"), true);
    }
}

/// Copies the rectangular column block (or slices at all active carets) to the clipboard.
pub(crate) fn copy_column_block_ui(app: &mut AppState) {
    app.sync_from_editor();
    ensure_primary_caret(app);
    let block = app.parity.multi_cursor.copy_column_block(&app.tab().text);
    let rows = app.parity.multi_cursor.caret_count();
    if copy_text_to_clipboard(app.hwnd, &block) {
        app.set_notice(format!("Copied column block ({rows} row(s))"), false);
    } else {
        app.set_notice_str("Clipboard busy — try again", true);
    }
    app.invalidate();
}

/// Pastes clipboard text as a rectangular column block across all active carets/rows.
pub(crate) fn paste_column_block_ui(app: &mut AppState) {
    if app.tab().read_only {
        app.notify_str("Document is read-only", true);
        return;
    }
    let Some(clip) = read_text_from_clipboard(app.hwnd) else {
        app.notify_str("Clipboard is empty", true);
        return;
    };
    app.sync_from_editor();
    ensure_primary_caret(app);
    let updated = app
        .parity
        .multi_cursor
        .paste_column_block(&app.tabs[app.active].text, &clip);
    let count = app.parity.multi_cursor.caret_count();
    apply_mc_text_update(app, updated, None);
    app.notify_owned(format!("Column-pasted across {count} caret(s)"), false);
}

/// Clears multi-cursor state without clobbering an active status notice (e.g. Undo/Redo).
pub(crate) fn clear_multicursor_silent(app: &mut AppState) {
    app.parity.multi_cursor.clear();
    sync_editor_mc_prop(app);
}

/// Clears multi-cursor selection back to a single caret.
pub(crate) fn clear_multicursor_ui(app: &mut AppState) {
    app.parity.multi_cursor.clear();
    sync_editor_mc_prop(app);
    app.notify_str("Multi-cursor cleared", false);
}
