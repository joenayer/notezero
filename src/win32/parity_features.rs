//! Wave-2 Markpad-parity Win32 integration:
//! 1. Bidirectional synchronized split scrolling with re-entrancy guard.
//! 2. 500 ms continuous unsaved scratchpad recovery via `RecoveryScheduler`.
//! 3. Idle-debounced Automatic Saving (`TIMER_AUTO_SAVE`).
//! 4. Compare with Disk (`diff_engine::diff_document`) + external conflict diff prompt.

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetDC, GetTextMetricsW, InvalidateRect, ReleaseDC, SelectObject, HFONT, TEXTMETRICW,
};
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_GETLINECOUNT, EM_LINESCROLL};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, KillTimer, SendMessageW, SetTimer, IDNO, IDYES, MB_ICONWARNING, MB_YESNOCANCEL,
};

use notezero::core::diff_engine::{compute_unified_diff, diff_document};
use notezero::core::encoding::compute_stats;
use notezero::core::file_watch::{
    clamp_cursor_to_char_boundary, encode_lossless_save_bytes, preserve_read_only_on_reload,
    read_and_decode_for_reload, reset_undo_for_reload, FileStamp,
};
use notezero::core::find_in_files::is_tab_unsaved;
use notezero::core::reader::{extract_outline, DocFormat};
use notezero::core::secret_shield::apply_secret_shield;
use notezero::core::session::RecoveryScheduler;
use notezero::core::settings::ReaderMode;
use notezero::core::sync_scroll::SyncScrollGuard;
use notezero::core::undo::UndoStack;

use crate::win32::app::{AppState, TabState};
use crate::win32::dialogs::{atomic_write_file, show_info};
use crate::win32::large_file::{fast_decode_owned, is_large_file};
use crate::win32::reader_view::ReaderViewState;
use crate::win32::session_io::save_session_journal;

pub(crate) const TIMER_RECOVERY: usize = 6;
pub(crate) const TIMER_AUTO_SAVE: usize = 7;
pub(crate) const RECOVERY_POLL_MS: u32 = 250;

/// Compact state bag held on `AppState` for all Wave-2 Markpad-parity features.
#[derive(Default)]
pub(crate) struct ParityState {
    pub(crate) sync_guard: SyncScrollGuard,
    pub(crate) recovery: RecoveryScheduler,
    pub(crate) modal_open: bool,
    pub(crate) macro_recorder: notezero::core::macros::MacroRecorder,
    pub(crate) compare: notezero::core::split_compare::SplitCompareSession,
    pub(crate) multi_cursor: notezero::core::multi_cursor::MultiCursorState,
    pub(crate) workspace: crate::win32::workspace_ui::WorkspaceUiState,
}

/// Returns monotonic milliseconds since system boot for recovery debouncing.
pub(crate) fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

/// Estimates visible line count inside the Win32 `EDIT` control from client height and font metrics.
fn editor_visible_lines(editor: HWND, font: HFONT) -> i32 {
    if editor.is_null() {
        return 1;
    }
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut line_h = 16i32;
    unsafe {
        let _ = GetClientRect(editor, &mut rc);
        let hdc = GetDC(editor);
        if !hdc.is_null() {
            let old = if !font.is_null() {
                SelectObject(hdc, font)
            } else {
                std::ptr::null_mut()
            };
            let mut tm: TEXTMETRICW = std::mem::zeroed();
            if GetTextMetricsW(hdc, &mut tm) != 0 && tm.tmHeight > 0 {
                line_h = tm.tmHeight + tm.tmExternalLeading.max(0);
            }
            if !old.is_null() {
                SelectObject(hdc, old);
            }
            ReleaseDC(editor, hdc);
        }
    }
    let h = (rc.bottom - rc.top).max(1);
    (h / line_h.max(1)).max(1)
}

/// Proportionally updates `reader_view.scroll_y` when the Win32 `EDIT` pane scrolls in Split mode.
pub(crate) fn sync_editor_to_reader(state: &mut AppState) {
    if !state.settings.sync_scroll
        || state.settings.reader_mode != ReaderMode::Split
        || state.editor.is_null()
        || state.parity.sync_guard.is_locked()
    {
        return;
    }
    let Some(rr) = state.reader_rect() else {
        return;
    };
    let vh = (rr.bottom - rr.top).max(1);
    let first_line = unsafe { SendMessageW(state.editor, EM_GETFIRSTVISIBLELINE, 0, 0) as i32 };
    let line_count = unsafe { SendMessageW(state.editor, EM_GETLINECOUNT, 0, 0) as i32 }.max(1);
    let vis_lines = editor_visible_lines(state.editor, state.editor_font);
    let content_h = state.tab().reader.content_height;

    if let Some(target_y) = state
        .parity
        .sync_guard
        .sync_from_editor(first_line, line_count, vis_lines, content_h, vh)
    {
        let prev = state.tab().reader.scroll_y;
        state.tab_mut().reader.scroll_y = target_y;
        state.tab_mut().reader.clamp_scroll(vh);
        if state.tab().reader.scroll_y != prev {
            unsafe {
                InvalidateRect(state.hwnd, &rr, 0);
            }
        }
    }
}

/// Proportionally updates the Win32 `EDIT` first visible line when `reader_view` scrolls in Split mode.
pub(crate) fn sync_reader_to_editor(state: &mut AppState) {
    if !state.settings.sync_scroll
        || state.settings.reader_mode != ReaderMode::Split
        || state.editor.is_null()
        || state.parity.sync_guard.is_locked()
    {
        return;
    }
    let Some(rr) = state.reader_rect() else {
        return;
    };
    let vh = (rr.bottom - rr.top).max(1);
    let scroll_y = state.tab().reader.scroll_y;
    let content_h = state.tab().reader.content_height;
    let line_count = unsafe { SendMessageW(state.editor, EM_GETLINECOUNT, 0, 0) as i32 }.max(1);
    let vis_lines = editor_visible_lines(state.editor, state.editor_font);

    if let Some(target_line) = state
        .parity
        .sync_guard
        .sync_from_reader(scroll_y, content_h, vh, line_count, vis_lines)
    {
        let cur_line = unsafe { SendMessageW(state.editor, EM_GETFIRSTVISIBLELINE, 0, 0) as i32 };
        let delta = target_line - cur_line;
        if delta != 0 {
            unsafe {
                SendMessageW(state.editor, EM_LINESCROLL, 0, delta as LPARAM);
            }
        }
        let actual_line =
            unsafe { SendMessageW(state.editor, EM_GETFIRSTVISIBLELINE, 0, 0) as i32 };
        state.parity.sync_guard.record_editor_line(actual_line);
    }
}

/// Toggles synchronized split-view scrolling and refreshes menus/UI.
pub(crate) fn toggle_sync_scroll(state: &mut AppState) {
    state.settings.sync_scroll = !state.settings.sync_scroll;
    state.parity.sync_guard.reset();
    state.refresh_menus();
    if state.settings.sync_scroll {
        sync_editor_to_reader(state);
    }
    state.invalidate();
}

/// Records an edit for 500 ms continuous scratchpad recovery and arms the idle Auto-Save timer.
pub(crate) fn mark_content_edited(state: &mut AppState) {
    crate::win32::fold_ui::reconcile_active_tab_folds(state);
    state.parity.recovery.mark_dirty(now_ms());
    state.session_dirty = true;
    arm_auto_save_timer(state);
}

/// Arms or resets the one-shot idle Auto-Save timer when `settings.auto_save` is enabled.
pub(crate) fn arm_auto_save_timer(state: &mut AppState) {
    if !state.settings.auto_save || state.hwnd.is_null() {
        return;
    }
    let delay = state.settings.auto_save_delay_ms.clamp(250, 60_000);
    unsafe {
        SetTimer(state.hwnd, TIMER_AUTO_SAVE, delay, None);
    }
}

/// Polls `RecoveryScheduler` on `TIMER_RECOVERY` and atomically flushes `NZS1` when due.
/// Performs zero disk writes when idle.
pub(crate) fn on_recovery_timer(state: &mut AppState) {
    let now = now_ms();
    let debounce = u64::from(state.settings.scratchpad_recovery_ms.clamp(100, 30_000));
    if !state.parity.recovery.should_flush(now, debounce) {
        return;
    }
    state.sync_from_editor();
    save_session_journal(state);
    state.parity.recovery.mark_flushed(now);
    state.session_dirty = false;
}

/// Immediately flushes any pending recovery/session state (used on window deactivate / close).
pub(crate) fn flush_recovery_now(state: &mut AppState) {
    if !state.parity.recovery.is_dirty() && !state.session_dirty {
        return;
    }
    state.sync_from_editor();
    save_session_journal(state);
    state.parity.recovery.mark_flushed(now_ms());
    state.session_dirty = false;
}

/// Handles `TIMER_AUTO_SAVE` firing after typing idle: atomically saves the active tab if
/// `auto_save` is enabled, it has a disk path, is dirty, has no external conflict, and no modal is open.
pub(crate) fn on_auto_save_timer(state: &mut AppState) {
    unsafe {
        KillTimer(state.hwnd, TIMER_AUTO_SAVE);
    }
    if !state.settings.auto_save || state.parity.modal_open {
        return;
    }
    let (has_path, is_dirty, conflicted) = {
        let tab = state.tab();
        (
            tab.path.clone(),
            is_tab_unsaved(tab.dirty, tab.meta_dirty, tab.editor_dirty),
            tab.conflict_notified_stamp.is_some() || tab.missing_notified,
        )
    };
    let Some(path) = has_path else {
        return;
    };
    if !is_dirty || conflicted {
        return;
    }

    state.sync_from_editor();
    let t = state.tab();
    if !is_tab_unsaved(t.dirty, t.meta_dirty, t.editor_dirty) {
        return;
    }
    let Some(bytes) = encode_lossless_save_bytes(
        &state.tab().text,
        state.tab().encoding,
        state.tab().line_ending,
    ) else {
        state.set_notice_str(
            "Auto-save skipped: switch encoding to UTF-8 to keep Unicode characters.",
            true,
        );
        return;
    };
    if let Err(err) = atomic_write_file(&path, &bytes) {
        state.notify_owned(format!("Auto-save failed: {err}"), true);
        return;
    }
    let tab = state.tab_mut();
    tab.clear_dirty();
    tab.undo.mark_saved();
    tab.file_stamp = FileStamp::read_from_path(&path);
    tab.conflict_notified_stamp = None;
    tab.missing_notified = false;
    state.set_notice_str("Auto-saved", false);
    state.parity.recovery.mark_dirty(now_ms());
    state.session_dirty = true;
    state.update_window_title();
    state.invalidate();
}

/// Toggles Automatic Saving, updating the menu checkmark, timer, and status bar indicator.
pub(crate) fn toggle_auto_save(state: &mut AppState) {
    state.settings.auto_save = !state.settings.auto_save;
    if state.settings.auto_save {
        let tab = state.tab();
        if tab.path.is_some() && is_tab_unsaved(tab.dirty, tab.meta_dirty, tab.editor_dirty) {
            arm_auto_save_timer(state);
        }
    } else {
        unsafe {
            KillTimer(state.hwnd, TIMER_AUTO_SAVE);
        }
    }
    state.refresh_menus();
    state.invalidate();
}

/// Reloads the active tab from disk while preserving scroll position and resetting dirty/conflict state.
pub(crate) fn reload_active_tab_from_disk(state: &mut AppState, path: &str, new_stamp: FileStamp) {
    let decoded = match read_and_decode_for_reload(path, None) {
        Ok(d) => d,
        Err(msg) => {
            state.notify_owned(msg, true);
            return;
        }
    };
    let parse_now = state.settings.reader_mode != ReaderMode::Source;
    let saved_scroll_y = state.tab().reader.scroll_y;
    let tab = state.tab_mut();
    let large = is_large_file(decoded.text.len());
    reset_undo_for_reload(&mut tab.undo, &decoded.text, large);
    tab.text = decoded.text;
    tab.encoding = decoded.encoding;
    tab.line_ending = decoded.line_ending;
    tab.read_only = preserve_read_only_on_reload(tab.read_only, decoded.read_only);
    tab.fold.unfold_all();
    tab.clear_dirty();
    tab.file_stamp = Some(new_stamp);
    tab.conflict_notified_stamp = None;
    tab.missing_notified = false;
    tab.cursor_byte = clamp_cursor_to_char_boundary(&tab.text, tab.cursor_byte);
    tab.reparse(parse_now);
    tab.reader.scroll_y = saved_scroll_y;

    state.parity.sync_guard.reset();
    state.load_active_tab_into_editor();
    if let Some(rr) = state.reader_rect() {
        let vh = (rr.bottom - rr.top).max(1);
        state.tab_mut().reader.clamp_scroll(vh);
    }
    if state.tab().follow_tail {
        crate::win32::agent_ui::scroll_active_tab_to_bottom(state);
        state.set_notice_str("Tailed external changes", false);
    } else {
        state.set_notice_str("Reloaded external changes", false);
    }
    state.invalidate();
}

/// Compares the active tab's buffer against its version on disk and opens a colored Diff tab
/// in `ReaderMode::Reader` (or shows a clean message when identical).
pub(crate) fn compare_active_tab_with_disk(state: &mut AppState) {
    state.sync_from_editor();
    let Some(path) = state.tab().path.clone() else {
        state.notify_str("Save file first to compare with disk", true);
        return;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        state.parity.modal_open = true;
        show_info(
            state.hwnd,
            "Compare with Disk",
            &format!("Could not read file on disk:\n{path}"),
        );
        state.parity.modal_open = false;
        return;
    };
    let (disk_text, _, _, _) = fast_decode_owned(bytes, None);
    let title = state.tab().title.clone();
    let local_text = state.tab().text.clone();
    let summary = compute_unified_diff(&local_text, &disk_text, 3);
    if summary.is_identical {
        state.set_notice_str("No differences — buffer matches disk", false);
        state.parity.modal_open = true;
        show_info(
            state.hwnd,
            "Compare with Disk",
            &format!("{title} matches the version on disk (0 differences)."),
        );
        state.parity.modal_open = false;
        state.invalidate();
        return;
    }

    let mut diff_doc = diff_document(&title, &local_text, &disk_text);
    apply_secret_shield(&mut diff_doc, state.settings.mask_secrets);
    let outline = extract_outline(&diff_doc);
    let stats = compute_stats(&summary.unified_text);
    let diff_tab = TabState {
        path: None,
        title: format!("Diff: {title}"),
        text: summary.unified_text,
        encoding: state.settings.default_encoding,
        line_ending: state.settings.default_line_ending,
        dirty: false,
        meta_dirty: false,
        editor_dirty: false,
        editor_hydrated_bytes: 0,
        undo: UndoStack::new_empty(),
        format: DocFormat::Diff,
        doc: Some(diff_doc),
        doc_gen: 1,
        outline,
        stats,
        reader: ReaderViewState {
            unmask_secrets: !state.settings.mask_secrets,
            ..ReaderViewState::default()
        },
        file_stamp: None,
        conflict_notified_stamp: None,
        missing_notified: false,
        follow_tail: false,
        read_only: false,
        bookmarks: notezero::core::bookmarks::BookmarkSet::default(),
        fold: notezero::core::code_fold::FoldState::default(),
        fold_cache: std::cell::RefCell::default(),
        cursor_byte: 0,
        cursor_line: 1,
        cursor_col: 1,
    };

    state.tabs.push(diff_tab);
    state.active = state.tabs.len() - 1;
    state.settings.reader_mode = ReaderMode::Reader;
    state.parity.sync_guard.reset();
    state.load_active_tab_into_editor();
    state.layout_children();
    state.notify_owned(
        format!(
            "Diff opened: +{} added · -{} removed",
            summary.added, summary.removed
        ),
        false,
    );
}

/// Prompts the user when an open dirty file is modified externally, offering:
/// Yes = Reload from Disk, No = Compare Changes in Diff Tab, Cancel = Keep Local.
pub(crate) fn prompt_external_conflict(state: &mut AppState, path: &str, new_stamp: FileStamp) {
    let title = state.tab().title.clone();
    {
        let tab = state.tab_mut();
        tab.conflict_notified_stamp = Some(new_stamp);
        tab.missing_notified = false;
    }
    if state.parity.modal_open {
        state.set_notice_str("File changed on disk — use File → Compare with Disk", true);
        state.invalidate();
        return;
    }
    let body = format!(
        "{title} was modified on disk while you have unsaved edits.\n\n\
         Yes: Reload from Disk\n\
         No: Compare Changes in Diff Tab\n\
         Cancel: Keep Local"
    );
    state.parity.modal_open = true;
    let choice = crate::win32::modal_util::show_message_box(
        state.hwnd,
        "External Changes Detected",
        &body,
        MB_YESNOCANCEL | MB_ICONWARNING,
    );
    state.parity.modal_open = false;

    match choice {
        IDYES => reload_active_tab_from_disk(state, path, new_stamp),
        IDNO => compare_active_tab_with_disk(state),
        _ => {
            state.set_notice_str(
                "File changed on disk — unsaved edits kept (File → Compare with Disk)",
                true,
            );
            state.invalidate();
        }
    }
}
