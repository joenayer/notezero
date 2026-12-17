//! Win32 UI integration for Multi-Cursor & Column Block Editing
//! (`Alt+Shift+Down/Up`, `Alt+Shift+C` Copy Column, `Alt+Shift+V` Paste Column, `Alt+Shift+Esc` Clear).

use notezero::core::multi_cursor::Caret;
use notezero::core::settings::ReaderMode;

use crate::win32::app::{AppState, StatusNotice, LARGE_FILE_THRESHOLD};
use crate::win32::commands_file::{copy_text_to_clipboard, read_text_from_clipboard};
use crate::win32::parity_features::mark_content_edited;

/// Adds a vertical caret below (`down = true`) or above (`down = false`) the active caret block.
pub(crate) fn add_caret_vertical(app: &mut AppState, down: bool) {
    app.sync_from_editor();
    if !app.parity.multi_cursor.is_multi() {
        let primary = Caret {
            line: app.tab().cursor_line.saturating_sub(1),
            col: app.tab().cursor_col.saturating_sub(1),
        };
        app.parity.multi_cursor.set_primary(primary);
    }
    let added = if down {
        app.parity
            .multi_cursor
            .add_caret_below(&app.tabs[app.active].text)
    } else {
        app.parity
            .multi_cursor
            .add_caret_above(&app.tabs[app.active].text)
    };
    let count = app.parity.multi_cursor.caret_count();
    app.status_notice = Some(if added {
        StatusNotice::info(format!(
            "Multi-cursor: {count} carets (Alt+Shift+V paste/insert across carets, Alt+Shift+C copy)"
        ))
    } else {
        StatusNotice::warn(format!("Multi-cursor: {count} carets (at document edge)"))
    });
    app.invalidate();
}

/// Copies the rectangular column block (or slices at all active carets) to the clipboard.
pub(crate) fn copy_column_block_ui(app: &mut AppState) {
    app.sync_from_editor();
    if !app.parity.multi_cursor.is_multi() {
        let primary = Caret {
            line: app.tab().cursor_line.saturating_sub(1),
            col: app.tab().cursor_col.saturating_sub(1),
        };
        app.parity.multi_cursor.set_primary(primary);
    }
    let block = app.parity.multi_cursor.copy_column_block(&app.tab().text);
    let rows = app.parity.multi_cursor.caret_count();
    if copy_text_to_clipboard(app.hwnd, &block) {
        app.status_notice = Some(StatusNotice::info(format!(
            "Copied column block ({rows} row(s))"
        )));
    } else {
        app.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
    }
    app.invalidate();
}

/// Pastes clipboard text as a rectangular column block across all active carets/rows.
pub(crate) fn paste_column_block_ui(app: &mut AppState) {
    if app.tab().read_only {
        app.status_notice = Some(StatusNotice::warn("Document is read-only"));
        app.invalidate();
        return;
    }
    let Some(clip) = read_text_from_clipboard(app.hwnd) else {
        app.status_notice = Some(StatusNotice::warn("Clipboard is empty"));
        app.invalidate();
        return;
    };
    app.sync_from_editor();
    if !app.parity.multi_cursor.is_multi() {
        let primary = Caret {
            line: app.tab().cursor_line.saturating_sub(1),
            col: app.tab().cursor_col.saturating_sub(1),
        };
        app.parity.multi_cursor.set_primary(primary);
    }
    let updated = app
        .parity
        .multi_cursor
        .paste_column_block(&app.tabs[app.active].text, &clip);
    let count = app.parity.multi_cursor.caret_count();
    if updated != app.tab().text {
        let parse_now = app.settings.reader_mode != ReaderMode::Source;
        let tab = app.tab_mut();
        tab.text = updated;
        if tab.text.len() <= LARGE_FILE_THRESHOLD {
            tab.undo.push(tab.text.clone());
        }
        tab.dirty = true;
        tab.reparse(parse_now);
        app.load_active_tab_into_editor();
        mark_content_edited(app);
    }
    app.status_notice = Some(StatusNotice::info(format!(
        "Column-pasted across {count} caret(s)"
    )));
    app.invalidate();
}

/// Clears multi-cursor selection back to a single caret.
pub(crate) fn clear_multicursor_ui(app: &mut AppState) {
    app.parity.multi_cursor.clear();
    app.status_notice = Some(StatusNotice::info("Multi-cursor cleared"));
    app.invalidate();
}
