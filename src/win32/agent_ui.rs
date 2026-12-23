//! Wave-3 AI-Agent & Power-User Win32 features:
//! - Live File Tail / Follow Mode (`Ctrl+Shift+F`, auto-scrolls on external disk reload)
//! - Reopen Closed Tab (`Ctrl+Shift+T`, up to 16-tab history stack)
//! - Clean AI Output (`Ctrl+Shift+K`, strips zero-width chars/preambles/trailing ws/escaped newlines)
//! - Pretty-Print JSON (`Ctrl+Shift+J`, zero-dependency JSON formatter)
//! - In-Reader Find scroll jump (`find_in_document`)

use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::UI::Controls::{EM_SCROLLCARET, EM_SETSEL};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use notezero::core::agent_tools::{clean_ai_output, format_json_pretty};
use notezero::core::encoding::{compute_stats, Encoding, LineEnding};
use notezero::core::file_watch::FileStamp;
use notezero::core::reader::{clean_llm_paste, detect_format, extract_outline};
use notezero::core::reader_search::find_in_document;
use notezero::core::settings::ReaderMode;
use notezero::core::undo::UndoStack;

use crate::win32::app::{AppState, StatusNotice, TabState};
use crate::win32::large_file::{is_large_file, parse_reader_document};
use crate::win32::parity_features::mark_content_edited;
use crate::win32::reader_view::ReaderViewState;

/// Snapshot of a recently closed tab for `Ctrl+Shift+T` (Reopen Closed Tab).
#[derive(Clone)]
pub(crate) struct ClosedTab {
    pub(crate) path: Option<String>,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) encoding: Encoding,
    pub(crate) line_ending: LineEnding,
    pub(crate) follow_tail: bool,
    pub(crate) dirty: bool,
    pub(crate) cursor_byte: usize,
    pub(crate) reader_scroll_y: i32,
}

/// Restores the most recently closed tab (`Ctrl+Shift+T`), preserving dirty text and scroll/caret.
pub(crate) fn reopen_closed_tab(state: &mut AppState) {
    let Some(snap) = state.closed_tabs.pop() else {
        state.status_notice = Some(StatusNotice::info("No recently closed tabs"));
        state.invalidate();
        return;
    };

    if !snap.dirty {
        if let Some(ref p) = snap.path {
            if std::path::Path::new(p).exists() {
                if state.open_file(p, Some(snap.encoding)) {
                    let tab = state.tab_mut();
                    tab.follow_tail = snap.follow_tail;
                    tab.cursor_byte = snap.cursor_byte.min(tab.text.len());
                    tab.reader.scroll_y = snap.reader_scroll_y.max(0);
                    state.refresh_menus();
                    state.invalidate();
                }
                return;
            }
        }
    }

    let parse_now = state.settings.reader_mode != ReaderMode::Source;
    let format = detect_format(snap.path.as_deref(), &snap.text);
    let stats = compute_stats(&snap.text);
    let (doc, outline) = if parse_now {
        let d = parse_reader_document(&snap.text, snap.path.as_deref());
        let o = extract_outline(&d);
        (Some(d), o)
    } else {
        (None, Vec::new())
    };
    let undo = if is_large_file(snap.text.len()) {
        UndoStack::new_empty()
    } else {
        UndoStack::new(snap.text.clone())
    };
    let reader = ReaderViewState {
        scroll_y: snap.reader_scroll_y.max(0),
        ..ReaderViewState::default()
    };
    let restored_cursor = snap.cursor_byte.min(snap.text.len());
    let restored = TabState {
        path: snap.path.clone(),
        title: snap.title,
        text: snap.text,
        encoding: snap.encoding,
        line_ending: snap.line_ending,
        dirty: snap.dirty || snap.path.is_none(),
        editor_dirty: false,
        editor_hydrated_bytes: 0,
        undo,
        format,
        doc,
        doc_gen: 1,
        outline,
        stats,
        reader,
        file_stamp: snap.path.as_deref().and_then(FileStamp::read_from_path),
        conflict_notified_stamp: None,
        missing_notified: false,
        follow_tail: snap.follow_tail,
        read_only: false,
        bookmarks: notezero::core::bookmarks::BookmarkSet::default(),
        fold: notezero::core::code_fold::FoldState::default(),
        fold_cache: std::cell::RefCell::default(),
        cursor_byte: restored_cursor,
        cursor_line: 1,
        cursor_col: 1,
    };

    state.tabs.push(restored);
    state.active = state.tabs.len() - 1;
    state.session_dirty = true;
    state.load_active_tab_into_editor();
    state.layout_children();
    state.refresh_menus();
    state.status_notice = Some(StatusNotice::info("Reopened closed tab"));
    state.invalidate();
}

/// Toggles Live File Tail / Follow Mode (`Ctrl+Shift+F`) on the active tab.
pub(crate) fn toggle_follow_tail(state: &mut AppState) {
    let enabled = !state.tab().follow_tail;
    state.tab_mut().follow_tail = enabled;
    if enabled {
        scroll_active_tab_to_bottom(state);
    }
    state.refresh_menus();
    state.status_notice = Some(StatusNotice::info(if enabled {
        "Follow File (Tail) enabled"
    } else {
        "Follow File (Tail) disabled"
    }));
    state.invalidate();
}

/// Scrolls both the Win32 `EDIT` pane and `reader_view` to the end of the active document.
pub(crate) fn scroll_active_tab_to_bottom(state: &mut AppState) {
    if !state.editor.is_null() {
        let end = i32::MAX as usize;
        unsafe {
            SendMessageW(state.editor, EM_SETSEL, end, end as LPARAM);
            SendMessageW(state.editor, EM_SCROLLCARET, 0, 0);
        }
    }
    if let Some(rr) = state.reader_rect() {
        let vh = (rr.bottom - rr.top).max(1);
        let max_scroll = (state.tab().reader.content_height - vh).max(0);
        state.tab_mut().reader.scroll_y = max_scroll;
        state.tab_mut().reader.clamp_scroll(vh);
    }
}

fn apply_active_tab_transform(state: &mut AppState, updated: String, notice: String) {
    let parse_now = state.settings.reader_mode != ReaderMode::Source;
    {
        let tab = state.tab_mut();
        if !is_large_file(updated.len()) {
            tab.undo.push(updated.clone());
        }
        tab.text = updated;
        tab.dirty = true;
        tab.reparse(parse_now);
    }
    state.load_active_tab_into_editor();
    mark_content_edited(state);
    state.status_notice = Some(StatusNotice::info(notice));
    state.update_window_title();
    state.invalidate();
}

/// Runs `clean_llm_paste` + `clean_ai_output` on the active tab buffer (`Ctrl+Shift+K`).
pub(crate) fn clean_active_tab_ai_output(state: &mut AppState) {
    if crate::win32::text_actions::reject_if_read_only(state) {
        return;
    }
    state.sync_from_editor();
    let original = state.tab().text.clone();
    let unescaped = clean_llm_paste(&original);
    let report = clean_ai_output(&unescaped);
    if report.text == original {
        state.status_notice = Some(StatusNotice::info("Document already clean"));
        state.invalidate();
        return;
    }

    let notice = format!(
        "Cleaned AI output ({} ZW, {} trailing ws{})",
        report.removed_zero_width,
        report.stripped_trailing_ws,
        if report.removed_preamble {
            ", preamble stripped"
        } else {
            ""
        }
    );
    apply_active_tab_transform(state, report.text, notice);
}

/// Pretty-prints JSON in the active tab buffer (`Ctrl+Shift+J`).
pub(crate) fn pretty_print_active_json(state: &mut AppState) {
    if crate::win32::text_actions::reject_if_read_only(state) {
        return;
    }
    state.sync_from_editor();
    let original = state.tab().text.clone();
    let Some(pretty) = format_json_pretty(&original) else {
        state.status_notice = Some(StatusNotice::warn(
            "Active document is not a valid JSON object or array",
        ));
        state.invalidate();
        return;
    };
    if pretty == original {
        state.status_notice = Some(StatusNotice::info("JSON already formatted"));
        state.invalidate();
        return;
    }

    apply_active_tab_transform(state, pretty, "Formatted JSON (2-space indent)".to_owned());
}

/// In Reader View, finds matches across rendered `DocBlock`s and scrolls to the next/prev block.
pub(crate) fn scroll_reader_to_find_match(
    state: &mut AppState,
    query: &str,
    case_sensitive: bool,
    forward: bool,
) -> Option<(usize, usize)> {
    let matches = {
        let doc = state.tab_mut().ensure_doc();
        find_in_document(doc, query, case_sensitive)
    };
    if matches.is_empty() {
        let r = &mut state.tab_mut().reader;
        r.last_find_query = query.to_owned();
        r.last_find_idx = None;
        return Some((0, 0));
    }
    let total = matches.len();
    let same_query = state.tab().reader.last_find_query == query;
    let prev_idx = if same_query {
        state.tab().reader.last_find_idx
    } else {
        None
    };

    let chosen_idx = match prev_idx {
        Some(idx) if idx < total => {
            if forward {
                (idx + 1) % total
            } else if idx == 0 {
                total - 1
            } else {
                idx - 1
            }
        }
        _ => {
            let cur_scroll = state.tab().reader.scroll_y;
            let tops = &state.tab().reader.block_tops;
            if forward {
                matches
                    .iter()
                    .position(|m| tops.get(m.block_index).copied().unwrap_or(0) >= cur_scroll)
                    .unwrap_or(0)
            } else {
                matches
                    .iter()
                    .rposition(|m| tops.get(m.block_index).copied().unwrap_or(0) <= cur_scroll)
                    .unwrap_or(total - 1)
            }
        }
    };

    let target_block = matches[chosen_idx].block_index;
    let top_opt = state.tab().reader.block_tops.get(target_block).copied();
    let rr_opt = state.reader_rect();
    {
        let r = &mut state.tab_mut().reader;
        r.last_find_query = query.to_owned();
        r.last_find_idx = Some(chosen_idx);
        if let Some(y) = top_opt {
            if let Some(rr) = rr_opt {
                let vh = (rr.bottom - rr.top).max(1);
                r.scroll_y = (y - 24).max(0);
                r.clamp_scroll(vh);
                r.pending_scroll_block = None;
            }
        } else {
            r.pending_scroll_block = Some(target_block);
        }
    }
    Some((chosen_idx + 1, total))
}
