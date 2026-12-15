//! Command dispatch, Find/Replace actions, clipboard helpers, and UTF-16 offset mapping
//! for `AppState`.

use std::path::Path;

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::UI::Controls::{
    EM_LINEINDEX, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL, EM_UNDO,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, SendMessageW, SetTimer, EN_CHANGE, EN_VSCROLL, WM_CLEAR,
    WM_CLOSE, WM_COPY, WM_CUT, WM_PASTE,
};

use notezero::core::encoding::{
    compute_stats, convert_line_ending, encode_bytes, is_dot_log, Encoding, LineEnding,
};
use notezero::core::file_watch::FileStamp;
use notezero::core::reader::{
    clean_llm_paste, detect_format, document_plain_text, export_html_with_palette, extract_outline,
    format_cf_html_with_palette, Document,
};
use notezero::core::search::{find_next, find_prev, match_summary, replace_all};
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};
use notezero::core::undo::UndoStack;

use crate::win32::app::{
    AppState, StatusNotice, TabState, LARGE_FILE_THRESHOLD, TIMER_LARGE_EDIT_SYNC,
};
use crate::win32::app_events::{ensure_editor_hydrated, ensure_editor_hydrated_to};
use crate::win32::dialogs::{
    atomic_write_file, choose_font_dialog, format_local_timestamp, open_file_dialog,
    prompt_save_changes, save_file_dialog, show_info, SaveChoice,
};
use crate::win32::large_file::{
    fast_decode_owned, initial_view_mode, is_large_file, parse_reader_document,
};
use crate::win32::parity_features::{
    compare_active_tab_with_disk, mark_content_edited, print_active_tab, sync_editor_to_reader,
    toggle_auto_save, toggle_sync_scroll,
};
use crate::win32::reader_view::ReaderViewState;
use crate::win32::settings_dialog::show_settings_dialog;
use crate::win32::{
    from_wide, to_wide, IDC_EDITOR, IDC_FIND_CLOSE, IDC_FIND_INPUT, IDC_FIND_NEXT, IDC_FIND_PREV,
    IDC_MATCH_CASE, IDC_REPLACE_ALL, IDC_REPLACE_NEXT, IDC_WRAP_AROUND, IDM_EDIT_COPY,
    IDM_EDIT_COPY_RICH, IDM_EDIT_CUT, IDM_EDIT_DELETE, IDM_EDIT_FIND, IDM_EDIT_FIND_NEXT,
    IDM_EDIT_FIND_PREV, IDM_EDIT_FONT, IDM_EDIT_GOTO, IDM_EDIT_PASTE, IDM_EDIT_PASTE_CLEAN,
    IDM_EDIT_REDO, IDM_EDIT_REPLACE, IDM_EDIT_SELECT_ALL, IDM_EDIT_SETTINGS, IDM_EDIT_TIME_DATE,
    IDM_EDIT_UNDO, IDM_ENC_ANSI, IDM_ENC_UTF16_BE, IDM_ENC_UTF16_LE, IDM_ENC_UTF8,
    IDM_ENC_UTF8_BOM, IDM_EOL_CR, IDM_EOL_CRLF, IDM_EOL_LF, IDM_FILE_AUTO_SAVE, IDM_FILE_CLOSE_TAB,
    IDM_FILE_COMPARE_DISK, IDM_FILE_EXIT, IDM_FILE_EXPORT_HTML, IDM_FILE_NEW_TAB,
    IDM_FILE_NEW_WINDOW, IDM_FILE_OPEN, IDM_FILE_PRINT, IDM_FILE_SAVE, IDM_FILE_SAVE_ALL,
    IDM_FILE_SAVE_AS, IDM_HELP_ABOUT, IDM_VIEW_ACCENT_PRESET, IDM_VIEW_ACCENT_SYSTEM,
    IDM_VIEW_MODE_READER, IDM_VIEW_MODE_SOURCE, IDM_VIEW_MODE_SPLIT, IDM_VIEW_NEXT_TAB,
    IDM_VIEW_OUTLINE, IDM_VIEW_PREV_TAB, IDM_VIEW_STATUS_BAR, IDM_VIEW_SYNC_SCROLL,
    IDM_VIEW_THEME_DARK, IDM_VIEW_THEME_LIGHT, IDM_VIEW_THEME_PAPER, IDM_VIEW_THEME_SYSTEM,
    IDM_VIEW_WORD_WRAP, IDM_VIEW_ZOOM_IN, IDM_VIEW_ZOOM_OUT, IDM_VIEW_ZOOM_RESET,
};

const CF_UNICODETEXT: u32 = 13;

impl TabState {
    pub(crate) fn reparse(&mut self, parse_now: bool) {
        self.format = detect_format(self.path.as_deref(), &self.text);
        self.stats = compute_stats(&self.text);
        self.doc_gen = self.doc_gen.wrapping_add(1);
        self.reader.invalidate_layout();
        if parse_now {
            let parsed = parse_reader_document(&self.text, self.path.as_deref());
            self.outline = extract_outline(&parsed);
            self.doc = Some(parsed);
        } else {
            self.doc = None;
            self.outline.clear();
        }
    }

    pub(crate) fn ensure_doc(&mut self) -> &Document {
        if self.doc.is_none() {
            let parsed = parse_reader_document(&self.text, self.path.as_deref());
            self.format = parsed.format;
            self.outline = extract_outline(&parsed);
            self.doc_gen = self.doc_gen.wrapping_add(1);
            self.reader.invalidate_layout();
            self.doc = Some(parsed);
        }
        self.doc.as_ref().expect("doc just populated")
    }
}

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
                self.open_file(&path, None);
            }
        }
        unsafe {
            DragFinish(hdrop);
        }
    }
    pub(crate) fn set_editor_selection(&mut self, start_lf: usize, end_lf: usize) {
        ensure_editor_hydrated_to(self, end_lf);
        let text = &self.tab().text;
        let s = utf8_lf_to_utf16_crlf(text, start_lf);
        let e = utf8_lf_to_utf16_crlf(text, end_lf);
        unsafe {
            SendMessageW(self.editor, EM_SETSEL, s, e as LPARAM);
            SendMessageW(self.editor, EM_SCROLLCARET, 0, 0);
        }
    }

    pub(crate) fn run_find(&mut self, forward: bool) {
        self.sync_from_editor();
        let query = self.find_bar.query();
        let opts = self.find_bar.options();
        if query.is_empty() {
            self.find_bar.set_match_count(0, 0, false);
            self.invalidate();
            return;
        }
        let text = self.tab().text.clone();
        let from = if forward {
            (self.tab().cursor_byte + 1).min(text.len())
        } else {
            self.tab().cursor_byte
        };
        let hit = if forward {
            find_next(&text, &query, from, opts)
        } else {
            find_prev(&text, &query, from, opts)
        };
        if let Some(m) = hit {
            self.tab_mut().cursor_byte = m.start;
            self.set_editor_selection(m.start, m.end);
            let (cur, total) = match_summary(&text, &query, m.start, opts);
            self.find_bar.set_match_count(cur, total, true);
        } else {
            self.find_bar.set_match_count(0, 0, true);
        }
        self.invalidate();
    }

    pub(crate) fn run_replace_next(&mut self) {
        self.sync_from_editor();
        let query = self.find_bar.query();
        let rep = self.find_bar.replacement();
        let opts = self.find_bar.options();
        if query.is_empty() {
            return;
        }
        let text = self.tab().text.clone();
        if let Some(m) = find_next(&text, &query, self.tab().cursor_byte, opts) {
            let mut updated = String::with_capacity(text.len() + rep.len());
            updated.push_str(&text[..m.start]);
            updated.push_str(&rep);
            updated.push_str(&text[m.end..]);
            let next_pos = m.start + rep.len();
            let parse_now = self.settings.reader_mode != ReaderMode::Source;
            let tab = self.tab_mut();
            tab.text = updated.clone();
            tab.dirty = true;
            if tab.text.len() <= LARGE_FILE_THRESHOLD {
                tab.undo.push(updated);
            }
            tab.cursor_byte = next_pos;
            tab.reparse(parse_now);
            self.load_active_tab_into_editor();
            self.set_editor_selection(next_pos, next_pos);
            let (cur, total) = match_summary(&self.tab().text, &query, next_pos, opts);
            self.find_bar.set_match_count(cur, total, true);
            self.invalidate();
        }
    }

    pub(crate) fn run_replace_all(&mut self) {
        self.sync_from_editor();
        let query = self.find_bar.query();
        let rep = self.find_bar.replacement();
        let opts = self.find_bar.options();
        if query.is_empty() {
            return;
        }
        let (updated, count) = replace_all(&self.tab().text, &query, &rep, opts);
        if count > 0 {
            let parse_now = self.settings.reader_mode != ReaderMode::Source;
            let tab = self.tab_mut();
            tab.text = updated.clone();
            tab.dirty = true;
            if tab.text.len() <= LARGE_FILE_THRESHOLD {
                tab.undo.push(updated);
            }
            tab.reparse(parse_now);
            self.load_active_tab_into_editor();
        }
        self.find_bar.set_match_count(0, 0, true);
        self.invalidate();
    }

    pub(crate) fn handle_command(&mut self, cmd_id: usize, notify: u16) {
        if cmd_id == IDC_EDITOR && notify == EN_VSCROLL as u16 {
            sync_editor_to_reader(self);
            return;
        }
        if cmd_id == IDC_EDITOR && notify == EN_CHANGE as u16 && !self.suppress_change {
            if is_large_file(self.tab().text.len())
                && self.settings.reader_mode == ReaderMode::Source
            {
                let became_dirty = !self.tab().dirty;
                {
                    let tab = self.tab_mut();
                    tab.dirty = true;
                    tab.editor_dirty = true;
                }
                mark_content_edited(self);
                unsafe {
                    SetTimer(self.hwnd, TIMER_LARGE_EDIT_SYNC, 400, None);
                }
                if became_dirty {
                    self.update_window_title();
                    self.invalidate();
                }
                return;
            }
            self.sync_from_editor();
            self.update_window_title();
            self.invalidate();
            return;
        }
        if cmd_id == IDC_FIND_INPUT && notify == EN_CHANGE as u16 {
            let q = self.find_bar.query();
            let opts = self.find_bar.options();
            let (cur, total) = match_summary(&self.tab().text, &q, self.tab().cursor_byte, opts);
            self.find_bar.set_match_count(cur, total, !q.is_empty());
            self.invalidate();
            return;
        }

        match cmd_id {
            IDM_FILE_NEW_TAB => self.new_tab(),
            IDM_FILE_NEW_WINDOW => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).spawn();
                }
            }
            IDM_FILE_OPEN => {
                if let Some(p) = open_file_dialog(self.hwnd) {
                    self.open_file(&p, None);
                }
            }
            IDM_FILE_SAVE => {
                self.save_tab(self.active, false);
            }
            IDM_FILE_SAVE_AS => {
                self.save_tab(self.active, true);
            }
            IDM_FILE_SAVE_ALL => {
                for i in 0..self.tabs.len() {
                    if self.tabs[i].dirty {
                        self.save_tab(i, false);
                    }
                }
            }
            IDM_FILE_AUTO_SAVE => toggle_auto_save(self),
            IDM_FILE_COMPARE_DISK => compare_active_tab_with_disk(self),
            IDM_FILE_PRINT => print_active_tab(self),
            IDM_FILE_EXPORT_HTML => {
                self.sync_from_editor();
                let default_name = format!("{}.html", self.tab().title);
                if let Some(out_path) = save_file_dialog(self.hwnd, &default_name, true) {
                    let semantic = self.palette.semantic;
                    let title = self.tab().title.clone();
                    let doc = self.tab_mut().ensure_doc();
                    let html = export_html_with_palette(doc, &title, &semantic);
                    if let Err(err) = atomic_write_file(&out_path, html.as_bytes()) {
                        show_info(self.hwnd, "Export Failed", &err);
                    }
                }
            }
            IDM_FILE_CLOSE_TAB => {
                self.close_tab(self.active);
            }
            IDM_FILE_EXIT => unsafe {
                SendMessageW(self.hwnd, WM_CLOSE, 0, 0);
            },
            IDM_EDIT_UNDO => {
                if let Some(prev) = self.tab_mut().undo.undo().map(str::to_owned) {
                    let parse_now = self.settings.reader_mode != ReaderMode::Source;
                    let tab = self.tab_mut();
                    tab.text = prev;
                    tab.dirty = true;
                    tab.reparse(parse_now);
                    self.load_active_tab_into_editor();
                    self.invalidate();
                } else if self.tab().text.len() > LARGE_FILE_THRESHOLD {
                    unsafe {
                        SendMessageW(self.editor, EM_UNDO, 0, 0);
                    }
                }
            }
            IDM_EDIT_REDO => {
                if let Some(next) = self.tab_mut().undo.redo().map(str::to_owned) {
                    let parse_now = self.settings.reader_mode != ReaderMode::Source;
                    let tab = self.tab_mut();
                    tab.text = next;
                    tab.dirty = true;
                    tab.reparse(parse_now);
                    self.load_active_tab_into_editor();
                    self.invalidate();
                }
            }
            IDM_EDIT_CUT => unsafe {
                SendMessageW(self.editor, WM_CUT, 0, 0);
            },
            IDM_EDIT_COPY => {
                if self.settings.reader_mode == ReaderMode::Reader {
                    copy_text_to_clipboard(self.hwnd, &self.tab().text);
                } else {
                    unsafe {
                        SendMessageW(self.editor, WM_COPY, 0, 0);
                    }
                }
            }
            IDM_EDIT_COPY_RICH => self.copy_rich_text(),
            IDM_EDIT_PASTE => unsafe {
                SendMessageW(self.editor, WM_PASTE, 0, 0);
            },
            IDM_EDIT_PASTE_CLEAN => {
                if let Some(clip) = read_text_from_clipboard(self.hwnd) {
                    let cleaned = convert_line_ending(&clean_llm_paste(&clip), LineEnding::Crlf);
                    let w = to_wide(&cleaned);
                    unsafe {
                        SendMessageW(self.editor, EM_REPLACESEL, 1, w.as_ptr() as LPARAM);
                    }
                }
            }
            IDM_EDIT_DELETE => unsafe {
                SendMessageW(self.editor, WM_CLEAR, 0, 0);
            },
            IDM_EDIT_FIND => {
                self.find_bar.open(false);
                self.layout_children();
                self.invalidate();
            }
            IDM_EDIT_REPLACE => {
                self.find_bar.open(true);
                self.layout_children();
                self.invalidate();
            }
            IDM_EDIT_FIND_NEXT | IDC_FIND_NEXT => self.run_find(true),
            IDM_EDIT_FIND_PREV | IDC_FIND_PREV => self.run_find(false),
            IDC_REPLACE_NEXT => self.run_replace_next(),
            IDC_REPLACE_ALL => self.run_replace_all(),
            IDC_MATCH_CASE | IDC_WRAP_AROUND => self.run_find(true),
            IDC_FIND_CLOSE => {
                self.find_bar.close();
                self.layout_children();
                unsafe {
                    SetFocus(self.editor);
                }
                self.invalidate();
            }
            IDM_EDIT_GOTO => {
                ensure_editor_hydrated(self);
                let _ = self.poll_editor_caret();
                let cur_ln = self.tab().cursor_line.max(1);
                let total_ln = self.tab().stats.lines;
                let next_ln = if cur_ln >= total_ln { 1 } else { cur_ln + 1 };
                let idx = unsafe { SendMessageW(self.editor, EM_LINEINDEX, next_ln - 1, 0) };
                if idx >= 0 {
                    unsafe {
                        SendMessageW(self.editor, EM_SETSEL, idx as WPARAM, idx as LPARAM);
                        SendMessageW(self.editor, EM_SCROLLCARET, 0, 0);
                    }
                }
                show_info(
                    self.hwnd,
                    "Go To Line",
                    &format!("Current line: {cur_ln} of {total_ln}."),
                );
            }
            IDM_EDIT_SELECT_ALL => {
                ensure_editor_hydrated(self);
                unsafe {
                    SendMessageW(self.editor, EM_SETSEL, 0, -1);
                }
            }
            IDM_EDIT_TIME_DATE => {
                let ts = to_wide(&format_local_timestamp());
                unsafe {
                    SendMessageW(self.editor, EM_REPLACESEL, 1, ts.as_ptr() as LPARAM);
                }
            }
            IDM_EDIT_FONT => {
                if let Some((name, pt)) = choose_font_dialog(
                    self.hwnd,
                    &self.settings.font_name,
                    self.settings.font_size,
                    self.window_dpi(),
                ) {
                    self.settings.font_name = name;
                    self.settings.font_size = pt;
                    self.rebuild_fonts_and_brushes();
                    self.invalidate();
                }
            }
            IDM_EDIT_SETTINGS => show_settings_dialog(self),
            IDM_VIEW_ZOOM_IN => {
                self.settings.zoom_percent = (self.settings.zoom_percent + 10).min(500);
                self.rebuild_fonts_and_brushes();
                self.invalidate();
            }
            IDM_VIEW_ZOOM_OUT => {
                self.settings.zoom_percent = (self.settings.zoom_percent - 10).max(25);
                self.rebuild_fonts_and_brushes();
                self.invalidate();
            }
            IDM_VIEW_ZOOM_RESET => {
                self.settings.zoom_percent = 100;
                self.rebuild_fonts_and_brushes();
                self.invalidate();
            }
            IDM_VIEW_STATUS_BAR => {
                self.settings.status_bar = !self.settings.status_bar;
                self.refresh_menus();
                self.layout_children();
                self.invalidate();
            }
            IDM_VIEW_WORD_WRAP => self.toggle_word_wrap(),
            IDM_VIEW_SYNC_SCROLL => toggle_sync_scroll(self),
            IDM_VIEW_MODE_READER => self.set_reader_mode(ReaderMode::Reader),
            IDM_VIEW_MODE_SPLIT => self.set_reader_mode(ReaderMode::Split),
            IDM_VIEW_MODE_SOURCE => self.set_reader_mode(ReaderMode::Source),
            IDM_VIEW_THEME_SYSTEM => self.apply_theme(ThemeMode::System),
            IDM_VIEW_THEME_LIGHT => self.apply_theme(ThemeMode::Light),
            IDM_VIEW_THEME_DARK => self.apply_theme(ThemeMode::Dark),
            IDM_VIEW_THEME_PAPER => self.apply_theme(ThemeMode::Paper),
            IDM_VIEW_ACCENT_SYSTEM => self.apply_accent_mode(AccentMode::System),
            IDM_VIEW_ACCENT_PRESET => self.apply_accent_mode(AccentMode::Preset),
            IDM_VIEW_OUTLINE => self.toggle_outline(),
            IDM_VIEW_NEXT_TAB => {
                let next = (self.active + 1) % self.tabs.len();
                self.select_tab(next);
            }
            IDM_VIEW_PREV_TAB => {
                let prev = if self.active == 0 {
                    self.tabs.len() - 1
                } else {
                    self.active - 1
                };
                self.select_tab(prev);
            }
            IDM_ENC_UTF8 => self.set_encoding(Encoding::Utf8),
            IDM_ENC_UTF8_BOM => self.set_encoding(Encoding::Utf8Bom),
            IDM_ENC_UTF16_LE => self.set_encoding(Encoding::Utf16Le),
            IDM_ENC_UTF16_BE => self.set_encoding(Encoding::Utf16Be),
            IDM_ENC_ANSI => self.set_encoding(Encoding::Ansi),
            IDM_EOL_CRLF => self.set_line_ending(LineEnding::Crlf),
            IDM_EOL_LF => self.set_line_ending(LineEnding::Lf),
            IDM_EOL_CR => self.set_line_ending(LineEnding::Cr),
            IDM_HELP_ABOUT => {
                show_info(
                    self.hwnd,
                    "About NoteZero",
                    concat!(
                        "NoteZero ",
                        env!("CARGO_PKG_VERSION"),
                        "\nThe sub-1 MB native Rust + Win32 Windows 11 Notepad for the agentic era —\n",
                        "zero bloat, zero Electron, zero telemetry, zero unsafe.\n\n",
                        "Fluent 2 Mica UI, Collapsible Document Outline,\n",
                        "1-Click Copy Rich Text (CF_HTML), Multi-Format Reader View,\n",
                        "and CVE-2026-20841 Link Guard."
                    ),
                );
            }
            _ => {}
        }
    }

    pub(crate) fn toggle_outline(&mut self) {
        self.settings.show_outline = !self.settings.show_outline;
        self.refresh_menus();
        self.layout_children();
        self.invalidate();
    }

    pub(crate) fn copy_rich_text(&mut self) {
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
            self.status_notice = Some(StatusNotice::info("Copied rich text"));
        } else {
            self.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
        }
        self.invalidate();
    }

    pub(crate) fn jump_to_source_line(&mut self, source_line: usize) {
        let target_line = source_line.max(1);
        if let Some(rr) = self.reader_rect() {
            let vh = (rr.bottom - rr.top).max(1);
            self.tab_mut().reader.scroll_to_source_line(target_line, vh);
        }
        if self.settings.reader_mode != ReaderMode::Reader && !self.editor.is_null() {
            let byte_pos = byte_offset_of_line(&self.tab().text, target_line);
            ensure_editor_hydrated_to(self, byte_pos);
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

    fn set_encoding(&mut self, enc: Encoding) {
        self.tab_mut().encoding = enc;
        self.tab_mut().dirty = true;
        self.refresh_menus();
        self.update_window_title();
        self.invalidate();
    }

    fn set_line_ending(&mut self, eol: LineEnding) {
        self.tab_mut().line_ending = eol;
        self.tab_mut().dirty = true;
        self.refresh_menus();
        self.update_window_title();
        self.invalidate();
    }

    pub(crate) fn open_file(&mut self, path: &str, force_enc: Option<Encoding>) {
        let Ok(bytes) = std::fs::read(path) else {
            show_info(
                self.hwnd,
                "NoteZero",
                &format!("Could not open file:\n{path}"),
            );
            return;
        };
        let (mut text, encoding, line_ending, mut stats) = fast_decode_owned(bytes, force_enc);
        let mut dirty = false;
        if is_dot_log(&text) {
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
            let parsed = parse_reader_document(&text, Some(path));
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
            reader: ReaderViewState::default(),
            file_stamp,
            conflict_notified_stamp: None,
            missing_notified: false,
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
    }

    pub(crate) fn save_tab(&mut self, idx: usize, save_as: bool) -> bool {
        if idx == self.active {
            self.sync_from_editor();
        }
        let target_path = if !save_as {
            self.tabs[idx].path.clone()
        } else {
            None
        }
        .or_else(|| save_file_dialog(self.hwnd, &self.tabs[idx].title, false));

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

pub(crate) fn read_edit_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    unsafe {
        GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    }
    from_wide(&buf)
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

fn byte_offset_of_line(lf_text: &str, line_1based: usize) -> usize {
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

fn copy_rich_to_clipboard(hwnd: HWND, cf_html: &str, plain_text: &str) -> bool {
    let html_fmt_name = to_wide("HTML Format");
    let cf_html_id = unsafe { RegisterClipboardFormatW(html_fmt_name.as_ptr()) };
    let wide = to_wide(&convert_line_ending(plain_text, LineEnding::Crlf));
    let html_bytes = cf_html.as_bytes();
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        let mut ok = false;
        if cf_html_id != 0 {
            let hmem_html = GlobalAlloc(GMEM_MOVEABLE, html_bytes.len() + 1);
            if !hmem_html.is_null() {
                let ptr = GlobalLock(hmem_html).cast::<u8>();
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(html_bytes.as_ptr(), ptr, html_bytes.len());
                    *ptr.add(html_bytes.len()) = 0;
                    GlobalUnlock(hmem_html);
                    if !SetClipboardData(cf_html_id, hmem_html).is_null() {
                        ok = true;
                    }
                }
            }
        }
        let byte_len = wide.len() * std::mem::size_of::<u16>();
        let hmem_txt = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if !hmem_txt.is_null() {
            let ptr = GlobalLock(hmem_txt).cast::<u16>();
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(hmem_txt);
                if !SetClipboardData(CF_UNICODETEXT, hmem_txt).is_null() {
                    ok = true;
                }
            }
        }
        CloseClipboard();
        ok
    }
}

fn copy_text_to_clipboard(hwnd: HWND, text: &str) {
    let wide = to_wide(&convert_line_ending(text, LineEnding::Crlf));
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return;
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if !hmem.is_null() {
            let ptr = GlobalLock(hmem).cast::<u16>();
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                GlobalUnlock(hmem);
                SetClipboardData(CF_UNICODETEXT, hmem);
            }
        }
        CloseClipboard();
    }
}

fn read_text_from_clipboard(hwnd: HWND) -> Option<String> {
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
