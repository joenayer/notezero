//! File open/save/close, drag-and-drop, Win32 clipboard, and UTF-16 offset helpers for `AppState`.

use std::path::Path;

use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};

use notezero::core::encoding::{
    compute_stats, convert_line_ending, encode_bytes, is_dot_log, Encoding, LineEnding,
};
use notezero::core::file_watch::FileStamp;
use notezero::core::reader::{detect_format, extract_outline};
use notezero::core::settings::ReaderMode;
use notezero::core::undo::UndoStack;

use crate::win32::app::{AppState, TabState};
use crate::win32::async_load::{decode_file_for_tab, LoadedFileData};
use crate::win32::dialogs::{
    atomic_write_file, format_local_timestamp, prompt_save_changes, save_file_dialog, show_info,
    SaveChoice,
};
use crate::win32::large_file::{initial_view_mode, is_large_file};
use crate::win32::reader_view::ReaderViewState;
use crate::win32::{from_wide, to_wide};

const CF_UNICODETEXT: u32 = 13;

impl AppState {
    pub(crate) fn handle_drop_files(&mut self, hdrop: HDROP) {
        let count = unsafe { DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0) };
        for i in 0..count {
            let len = unsafe { DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0) };
            if len > 0 {
                let mut buf = vec![0u16; (len + 1) as usize];
                unsafe {
                    DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32);
                }
                let path = from_wide(&buf);
                self.open_file_async(&path, None);
            }
        }
        unsafe {
            DragFinish(hdrop);
        }
    }

    /// Starts non-blocking background file load + delayed Fluent 2 loading bar.
    pub(crate) fn open_file_async(&mut self, path: &str, force_enc: Option<Encoding>) {
        self.loader
            .start_open(self.hwnd, path.to_owned(), force_enc);
        self.invalidate();
    }

    /// Completes an off-UI-thread file open posted via `WM_APP_FILE_LOADED`.
    pub(crate) fn handle_async_file_loaded(&mut self, load_id: usize) {
        let Some(res) = self.loader.take_completed(load_id) else {
            return;
        };
        match res.outcome {
            Ok(data) => {
                let total_bytes = data.text.len();
                self.install_loaded_file(data);
                if self.loader.has_in_flight() {
                    // Keep loading bar active until all concurrent multi-file opens finish.
                } else if self.tab().editor_hydrated_bytes < total_bytes {
                    self.loader.notify_hydration(
                        self.hwnd,
                        self.tab().editor_hydrated_bytes,
                        total_bytes,
                    );
                } else {
                    self.loader.complete_bar(self.hwnd);
                }
            }
            Err(err_msg) => {
                if !self.loader.has_in_flight() {
                    self.loader.bar.cancel();
                }
                self.invalidate();
                show_info(self.hwnd, "NoteZero", &err_msg);
                let _ = res.path;
            }
        }
    }

    fn install_loaded_file(&mut self, data: LoadedFileData) {
        let path = data.path;
        let target_mode = data.target_mode;
        let new_tab = TabState {
            path: Some(path.clone()),
            title: data.title,
            text: data.text,
            encoding: data.encoding,
            line_ending: data.line_ending,
            dirty: data.dirty,
            editor_dirty: false,
            editor_hydrated_bytes: 0,
            undo: data.undo,
            format: data.format,
            doc: data.doc,
            doc_gen: 1,
            outline: data.outline,
            stats: data.stats,
            reader: ReaderViewState {
                unmask_secrets: !self.settings.mask_secrets,
                ..Default::default()
            },
            file_stamp: data.file_stamp,
            conflict_notified_stamp: None,
            missing_notified: false,
            follow_tail: false,
            read_only: data.read_only,
            bookmarks: notezero::core::bookmarks::BookmarkSet::default(),
            cursor_byte: 0,
            cursor_line: 1,
            cursor_col: 1,
        };
        let reuse = self.tabs.len() == 1
            && self.tabs[0].path.is_none()
            && !self.tabs[0].dirty
            && self.tabs[0].text.is_empty();
        if reuse {
            self.tabs[0] = new_tab;
            self.active = 0;
        } else {
            self.sync_from_editor();
            self.tabs.push(new_tab);
            self.active = self.tabs.len() - 1;
        }
        self.settings.reader_mode = target_mode;
        self.settings.add_recent(&path);
        self.parity.sync_guard.reset();
        self.session_dirty = true;
        self.load_active_tab_into_editor();
        self.layout_children();
        self.invalidate();
    }

    pub(crate) fn open_file(&mut self, path: &str, force_enc: Option<Encoding>) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            show_info(
                self.hwnd,
                "NoteZero",
                &format!("Could not open file:\n{path}"),
            );
            return false;
        };
        let (mut text, encoding, line_ending, mut stats, read_only) =
            match decode_file_for_tab(path, bytes, force_enc) {
                Ok(v) => v,
                Err(msg) => {
                    show_info(self.hwnd, "NoteZero", &msg);
                    return false;
                }
            };
        let mut dirty = false;
        if !read_only && is_dot_log(&text) {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&format_local_timestamp());
            text.push('\n');
            stats = compute_stats(&text);
            dirty = true;
        }
        let title = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(path)
            .to_owned();
        let format = detect_format(Some(path), &text);
        let target_mode = initial_view_mode(format, text.len());
        let (doc, outline) = if target_mode != ReaderMode::Source {
            let parsed = crate::win32::large_file::parse_reader_document_with_options(
                &text,
                Some(path),
                self.settings.mask_secrets,
            );
            let ol = extract_outline(&parsed);
            (Some(parsed), ol)
        } else {
            (None, Vec::new())
        };
        let undo = if is_large_file(text.len()) {
            UndoStack::new_empty()
        } else {
            UndoStack::new(text.clone())
        };
        let file_stamp = FileStamp::read_from_path(path);
        let new_tab = TabState {
            path: Some(path.to_owned()),
            title,
            text,
            encoding,
            line_ending,
            dirty,
            editor_dirty: false,
            editor_hydrated_bytes: 0,
            undo,
            format,
            doc,
            doc_gen: 1,
            outline,
            stats,
            reader: ReaderViewState {
                unmask_secrets: !self.settings.mask_secrets,
                ..Default::default()
            },
            file_stamp,
            conflict_notified_stamp: None,
            missing_notified: false,
            follow_tail: false,
            read_only,
            bookmarks: notezero::core::bookmarks::BookmarkSet::default(),
            cursor_byte: 0,
            cursor_line: 1,
            cursor_col: 1,
        };

        let reuse = self.tabs.len() == 1
            && self.tabs[0].path.is_none()
            && !self.tabs[0].dirty
            && self.tabs[0].text.is_empty();
        if reuse {
            self.tabs[0] = new_tab;
            self.active = 0;
        } else {
            self.sync_from_editor();
            self.tabs.push(new_tab);
            self.active = self.tabs.len() - 1;
        }

        self.settings.reader_mode = target_mode;
        self.settings.add_recent(path);
        self.parity.sync_guard.reset();
        self.session_dirty = true;
        self.load_active_tab_into_editor();
        self.layout_children();
        self.invalidate();
        true
    }

    pub(crate) fn save_tab(&mut self, idx: usize, save_as: bool) -> bool {
        if idx == self.active {
            self.sync_from_editor();
        }
        let force_save_as =
            save_as || self.tabs[idx].format == notezero::core::reader::DocFormat::OneNote;
        let suggested = if self.tabs[idx].format == notezero::core::reader::DocFormat::OneNote {
            let stem = self.tabs[idx]
                .title
                .rsplit_once('.')
                .map_or(self.tabs[idx].title.as_str(), |(s, _)| s);
            format!("{stem}.md")
        } else {
            self.tabs[idx].title.clone()
        };
        let target_path = if !force_save_as {
            self.tabs[idx].path.clone()
        } else {
            None
        }
        .or_else(|| save_file_dialog(self.hwnd, &suggested, false));

        let Some(path) = target_path else {
            return false;
        };
        let (bytes, _lossy) = encode_bytes(
            &self.tabs[idx].text,
            self.tabs[idx].encoding,
            self.tabs[idx].line_ending,
        );
        if let Err(err) = atomic_write_file(&path, &bytes) {
            show_info(self.hwnd, "Save Failed", &err);
            return false;
        }
        let title = Path::new(&path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&path)
            .to_owned();
        let parse_now = self.settings.reader_mode != ReaderMode::Source;
        let tab = &mut self.tabs[idx];
        tab.path = Some(path.clone());
        tab.title = title;
        tab.dirty = false;
        tab.undo.mark_saved();
        tab.read_only = false;
        tab.file_stamp = FileStamp::read_from_path(&path);
        tab.conflict_notified_stamp = None;
        tab.missing_notified = false;
        tab.reparse(parse_now);
        self.settings.add_recent(&path);
        self.session_dirty = true;
        if idx == self.active {
            self.update_window_title();
        }
        self.invalidate();
        true
    }

    pub(crate) fn close_tab(&mut self, idx: usize) -> bool {
        if idx >= self.tabs.len() {
            return true;
        }
        if idx == self.active {
            self.sync_from_editor();
        }
        if self.tabs[idx].dirty {
            match prompt_save_changes(self.hwnd, &self.tabs[idx].title) {
                SaveChoice::Save => {
                    if !self.save_tab(idx, false) {
                        return false;
                    }
                }
                SaveChoice::Cancel => return false,
                SaveChoice::DontSave => {}
            }
        }
        if self.tabs[idx].path.is_some() || !self.tabs[idx].text.trim().is_empty() {
            let snap = crate::win32::agent_ui::ClosedTab {
                path: self.tabs[idx].path.clone(),
                title: self.tabs[idx].title.clone(),
                text: self.tabs[idx].text.clone(),
                encoding: self.tabs[idx].encoding,
                line_ending: self.tabs[idx].line_ending,
                follow_tail: self.tabs[idx].follow_tail,
                dirty: self.tabs[idx].dirty,
                cursor_byte: self.tabs[idx].cursor_byte,
                reader_scroll_y: self.tabs[idx].reader.scroll_y,
            };
            self.closed_tabs.push(snap);
            if self.closed_tabs.len() > 16 {
                self.closed_tabs.remove(0);
            }
        }
        if self.tabs.len() == 1 {
            self.tabs[0] = TabState::new_empty(&self.settings);
            self.active = 0;
        } else {
            self.tabs.remove(idx);
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len() - 1;
            }
        }
        self.session_dirty = true;
        self.load_active_tab_into_editor();
        self.layout_children();
        self.invalidate();
        true
    }
}

/// Reads the Win32 EDIT buffer and normalizes CRLF -> LF in a single UTF-16 pass
/// (avoiding a second full-buffer allocation via `convert_line_ending`).
pub(crate) fn read_edit_text_lf(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    let used = (copied.max(0) as usize).min(buf.len());
    let slice = &buf[..used];
    let mut out = String::with_capacity(used);
    for decoded in char::decode_utf16(slice.iter().copied()) {
        let ch = decoded.unwrap_or(char::REPLACEMENT_CHARACTER);
        if ch != '\r' && ch != '\0' {
            out.push(ch);
        }
    }
    out
}

pub(crate) fn utf16_offset_to_utf8_lf(crlf_text: &str, u16_pos: usize) -> usize {
    let mut u16_seen = 0usize;
    let mut lf_bytes = 0usize;
    for ch in crlf_text.chars() {
        if u16_seen >= u16_pos {
            break;
        }
        u16_seen += ch.len_utf16();
        if ch != '\r' {
            lf_bytes += ch.len_utf8();
        }
    }
    lf_bytes
}

pub(crate) fn utf8_lf_to_utf16_crlf(lf_text: &str, lf_byte: usize) -> usize {
    let clamped = lf_byte.min(lf_text.len());
    let mut safe = clamped;
    while safe > 0 && !lf_text.is_char_boundary(safe) {
        safe -= 1;
    }
    let mut u16_count = 0usize;
    for ch in lf_text[..safe].chars() {
        if ch == '\n' {
            u16_count += 2;
        } else {
            u16_count += ch.len_utf16();
        }
    }
    u16_count
}

pub(crate) fn byte_offset_of_line(lf_text: &str, line_1based: usize) -> usize {
    if line_1based <= 1 {
        return 0;
    }
    let mut cur = 1usize;
    for (idx, b) in lf_text.bytes().enumerate() {
        if b == b'\n' {
            cur += 1;
            if cur == line_1based {
                return (idx + 1).min(lf_text.len());
            }
        }
    }
    lf_text.len()
}

/// Allocates a `GMEM_MOVEABLE` block, copies `bytes` into it, and transfers ownership
/// to the Win32 clipboard via `SetClipboardData`. Frees `hmem` via `GlobalFree` if
/// `GlobalLock` or `SetClipboardData` fails (MSDN: caller retains ownership on error).
unsafe fn set_clipboard_bytes(format: u32, bytes: &[u8]) -> bool {
    let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
    if hmem.is_null() {
        return false;
    }
    let ptr = GlobalLock(hmem).cast::<u8>();
    if ptr.is_null() {
        GlobalFree(hmem);
        return false;
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    GlobalUnlock(hmem);
    if SetClipboardData(format, hmem).is_null() {
        GlobalFree(hmem);
        return false;
    }
    true
}

pub(crate) fn copy_rich_to_clipboard(hwnd: HWND, cf_html: &str, plain_text: &str) -> bool {
    let html_fmt_name = to_wide("HTML Format");
    let cf_html_id = unsafe { RegisterClipboardFormatW(html_fmt_name.as_ptr()) };
    let wide = to_wide(&convert_line_ending(plain_text, LineEnding::Crlf));
    let mut html_nul = Vec::with_capacity(cf_html.len() + 1);
    html_nul.extend_from_slice(cf_html.as_bytes());
    html_nul.push(0);
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        let mut ok = false;
        if cf_html_id != 0 && set_clipboard_bytes(cf_html_id, &html_nul) {
            ok = true;
        }
        let byte_len = wide.len() * std::mem::size_of::<u16>();
        let wide_bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), byte_len);
        if set_clipboard_bytes(CF_UNICODETEXT, wide_bytes) {
            ok = true;
        }
        CloseClipboard();
        ok
    }
}

pub(crate) fn copy_text_to_clipboard(hwnd: HWND, text: &str) -> bool {
    let wide = to_wide(&convert_line_ending(text, LineEnding::Crlf));
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        let wide_bytes = std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), byte_len);
        let ok = set_clipboard_bytes(CF_UNICODETEXT, wide_bytes);
        CloseClipboard();
        ok
    }
}

pub(crate) fn read_text_from_clipboard(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let result = if !handle.is_null() {
            let ptr = GlobalLock(handle).cast::<u16>();
            if ptr.is_null() {
                None
            } else {
                let mut len = 0usize;
                while *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let s = String::from_utf16_lossy(slice);
                GlobalUnlock(handle);
                Some(s)
            }
        } else {
            None
        };
        CloseClipboard();
        result
    }
}

impl AppState {
    pub(crate) fn copy_rich_text(&mut self) {
        use notezero::core::reader::{document_plain_text, format_cf_html_with_palette};
        self.sync_from_editor();
        let semantic = self.palette.semantic;
        let (cf_html, plain) = {
            let doc = self.tab_mut().ensure_doc();
            (
                format_cf_html_with_palette(doc, &semantic),
                document_plain_text(doc),
            )
        };
        if copy_rich_to_clipboard(self.hwnd, &cf_html, &plain) {
            self.status_notice = Some(crate::win32::app::StatusNotice::info("Copied rich text"));
        } else {
            self.status_notice = Some(crate::win32::app::StatusNotice::warn(
                "Clipboard busy — try again",
            ));
        }
        self.invalidate();
    }

    pub(crate) fn jump_to_source_line(&mut self, source_line: usize) {
        use windows_sys::Win32::Foundation::{LPARAM, WPARAM};
        use windows_sys::Win32::UI::Controls::{EM_LINEINDEX, EM_SCROLLCARET, EM_SETSEL};
        use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;
        let target_line = source_line.max(1);
        if let Some(rr) = self.reader_rect() {
            let vh = (rr.bottom - rr.top).max(1);
            self.tab_mut().reader.scroll_to_source_line(target_line, vh);
        }
        if self.settings.reader_mode != ReaderMode::Reader && !self.editor.is_null() {
            let byte_pos = byte_offset_of_line(&self.tab().text, target_line);
            crate::win32::app_events::ensure_editor_hydrated_to(self, byte_pos);
            let line_idx = target_line.saturating_sub(1);
            let char_idx = unsafe { SendMessageW(self.editor, EM_LINEINDEX, line_idx, 0) };
            if char_idx >= 0 {
                unsafe {
                    SendMessageW(
                        self.editor,
                        EM_SETSEL,
                        char_idx as WPARAM,
                        char_idx as LPARAM,
                    );
                    SendMessageW(self.editor, EM_SCROLLCARET, 0, 0);
                }
            }
            let tab = self.tab_mut();
            tab.cursor_byte = byte_pos;
            tab.cursor_line = target_line;
            tab.cursor_col = 1;
        }
        self.invalidate();
    }
}
