//! Command dispatch, Find/Replace actions, and editor navigation for `AppState`.

use windows_sys::Win32::Foundation::{LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::{
    EM_LINEINDEX, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL, EM_UNDO,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageW, SetTimer, EN_CHANGE, EN_VSCROLL, WM_CLEAR, WM_CLOSE, WM_COPY, WM_CUT, WM_PASTE,
};

use notezero::core::encoding::{compute_stats, convert_line_ending, Encoding, LineEnding};
use notezero::core::reader::{
    clean_llm_paste, detect_format, document_plain_text, export_html_with_palette, extract_outline,
    format_cf_html_with_palette, Document,
};
use notezero::core::search::{
    find_next_mode, find_prev_mode, match_summary_mode, replace_all_mode, replace_first_mode,
};
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};

use crate::win32::agent_ui::{
    clean_active_tab_ai_output, pretty_print_active_json, reopen_closed_tab,
    scroll_reader_to_find_match, toggle_follow_tail,
};
use crate::win32::app::{
    AppState, StatusNotice, TabState, LARGE_FILE_THRESHOLD, TIMER_LARGE_EDIT_SYNC,
};
use crate::win32::app_events::{ensure_editor_hydrated, ensure_editor_hydrated_to};
use crate::win32::commands_file::{
    byte_offset_of_line, copy_rich_to_clipboard, copy_text_to_clipboard, read_text_from_clipboard,
};
pub(crate) use crate::win32::commands_file::{
    read_edit_text, utf16_offset_to_utf8_lf, utf8_lf_to_utf16_crlf,
};
use crate::win32::dialogs::{
    atomic_write_file, choose_font_dialog, format_local_timestamp, open_file_dialog,
    save_file_dialog, show_info,
};
use crate::win32::goto_dialog::show_goto_line_dialog;
use crate::win32::large_file::{is_large_file, parse_reader_document};
use crate::win32::palette_dialog::show_command_palette;
use crate::win32::parity_features::{
    compare_active_tab_with_disk, mark_content_edited, print_active_tab, sync_editor_to_reader,
    toggle_auto_save, toggle_sync_scroll,
};
use crate::win32::settings_dialog::show_settings_dialog;
use crate::win32::text_actions::{
    close_other_tabs, close_tabs_to_right, copy_tab_path, open_tab_folder, open_tab_in_new_window,
    run_text_action, toggle_read_only, TextAction,
};
use crate::win32::{
    to_wide, IDC_EDITOR, IDC_FIND_CLOSE, IDC_FIND_EXTENDED, IDC_FIND_INPUT, IDC_FIND_NEXT,
    IDC_FIND_PREV, IDC_FIND_REGEX, IDC_MATCH_CASE, IDC_REPLACE_ALL, IDC_REPLACE_NEXT,
    IDC_WRAP_AROUND, IDM_EDIT_CASE_LOWER, IDM_EDIT_CASE_TITLE, IDM_EDIT_CASE_UPPER,
    IDM_EDIT_CLEAN_AI, IDM_EDIT_COMMAND_PALETTE, IDM_EDIT_COPY, IDM_EDIT_COPY_RICH, IDM_EDIT_CUT,
    IDM_EDIT_DEDUPE_LINES, IDM_EDIT_DELETE, IDM_EDIT_DUPLICATE_LINE, IDM_EDIT_FIND,
    IDM_EDIT_FIND_NEXT, IDM_EDIT_FIND_PREV, IDM_EDIT_FONT, IDM_EDIT_FORMAT_JSON, IDM_EDIT_GOTO,
    IDM_EDIT_MD_BOLD, IDM_EDIT_MD_CODE, IDM_EDIT_MD_ITALIC, IDM_EDIT_MOVE_LINE_DOWN,
    IDM_EDIT_MOVE_LINE_UP, IDM_EDIT_PASTE, IDM_EDIT_PASTE_CLEAN, IDM_EDIT_READ_ONLY, IDM_EDIT_REDO,
    IDM_EDIT_REMOVE_EMPTY, IDM_EDIT_REPLACE, IDM_EDIT_SELECT_ALL, IDM_EDIT_SETTINGS,
    IDM_EDIT_SORT_ASC, IDM_EDIT_SORT_DESC, IDM_EDIT_TIME_DATE, IDM_EDIT_TRIM_TRAILING,
    IDM_EDIT_UNDO, IDM_ENC_ANSI, IDM_ENC_UTF16_BE, IDM_ENC_UTF16_LE, IDM_ENC_UTF8,
    IDM_ENC_UTF8_BOM, IDM_EOL_CR, IDM_EOL_CRLF, IDM_EOL_LF, IDM_FILE_AUTO_SAVE,
    IDM_FILE_CLOSE_OTHERS, IDM_FILE_CLOSE_RIGHT, IDM_FILE_CLOSE_TAB, IDM_FILE_COMPARE_DISK,
    IDM_FILE_COPY_PATH, IDM_FILE_EXIT, IDM_FILE_EXPORT_HTML, IDM_FILE_MOVE_TAB_NEW_WINDOW,
    IDM_FILE_NEW_TAB, IDM_FILE_NEW_WINDOW, IDM_FILE_OPEN, IDM_FILE_OPEN_FOLDER, IDM_FILE_PRINT,
    IDM_FILE_REOPEN_CLOSED, IDM_FILE_SAVE, IDM_FILE_SAVE_ALL, IDM_FILE_SAVE_AS, IDM_HELP_ABOUT,
    IDM_VIEW_ACCENT_PRESET, IDM_VIEW_ACCENT_SYSTEM, IDM_VIEW_FOLLOW_TAIL, IDM_VIEW_MODE_READER,
    IDM_VIEW_MODE_SOURCE, IDM_VIEW_MODE_SPLIT, IDM_VIEW_NEXT_TAB, IDM_VIEW_OUTLINE,
    IDM_VIEW_PREV_TAB, IDM_VIEW_STATUS_BAR, IDM_VIEW_SYNC_SCROLL, IDM_VIEW_THEME_DARK,
    IDM_VIEW_THEME_LIGHT, IDM_VIEW_THEME_PAPER, IDM_VIEW_THEME_SYSTEM, IDM_VIEW_WORD_WRAP,
    IDM_VIEW_ZOOM_IN, IDM_VIEW_ZOOM_OUT, IDM_VIEW_ZOOM_RESET,
};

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
            return self.doc.insert(parsed);
        }
        self.doc
            .get_or_insert_with(|| parse_reader_document(&self.text, self.path.as_deref()))
    }
}

impl AppState {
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
        let mode = self.find_bar.mode();
        if query.is_empty() {
            self.find_bar.set_match_count(0, 0, false);
            self.invalidate();
            return;
        }
        if self.settings.reader_mode == ReaderMode::Reader {
            if let Some((cur, total)) =
                scroll_reader_to_find_match(self, &query, opts.case_sensitive, forward)
            {
                self.find_bar.set_match_count(cur, total, true);
                self.invalidate();
                return;
            }
        }
        let text = self.tab().text.clone();
        let from = if forward {
            (self.tab().cursor_byte + 1).min(text.len())
        } else {
            self.tab().cursor_byte
        };
        let hit = if forward {
            find_next_mode(&text, &query, from, opts, mode)
        } else {
            find_prev_mode(&text, &query, from, opts, mode)
        };
        if let Some(m) = hit {
            self.tab_mut().cursor_byte = m.start;
            self.set_editor_selection(m.start, m.end);
            let (cur, total) = match_summary_mode(&text, &query, m.start, opts, mode);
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
        let mode = self.find_bar.mode();
        if query.is_empty() {
            return;
        }
        let text = self.tab().text.clone();
        if let Some((updated, next_pos)) =
            replace_first_mode(&text, &query, &rep, self.tab().cursor_byte, opts, mode)
        {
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
            let (cur, total) = match_summary_mode(&self.tab().text, &query, next_pos, opts, mode);
            self.find_bar.set_match_count(cur, total, true);
            self.invalidate();
        }
    }

    pub(crate) fn run_replace_all(&mut self) {
        self.sync_from_editor();
        let query = self.find_bar.query();
        let rep = self.find_bar.replacement();
        let opts = self.find_bar.options();
        let mode = self.find_bar.mode();
        if query.is_empty() {
            return;
        }
        let (updated, count) = replace_all_mode(&self.tab().text, &query, &rep, opts, mode);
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
                let modified = unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW(
                        self.editor,
                        windows_sys::Win32::UI::Controls::EM_GETMODIFY,
                        0,
                        0,
                    )
                } != 0;
                if !modified {
                    return;
                }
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
            let mode = self.find_bar.mode();
            let (cur, total) =
                match_summary_mode(&self.tab().text, &q, self.tab().cursor_byte, opts, mode);
            self.find_bar.set_match_count(cur, total, !q.is_empty());
            self.invalidate();
            return;
        }

        match cmd_id {
            IDM_FILE_NEW_TAB => self.new_tab(),
            IDM_FILE_NEW_WINDOW => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--new-window").spawn();
                }
            }
            IDM_FILE_OPEN => {
                if let Some(p) = open_file_dialog(self.hwnd) {
                    self.open_file_async(&p, None);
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
            IDM_FILE_REOPEN_CLOSED => reopen_closed_tab(self),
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
            IDM_FILE_CLOSE_OTHERS => close_other_tabs(self, self.active),
            IDM_FILE_CLOSE_RIGHT => close_tabs_to_right(self, self.active),
            IDM_FILE_COPY_PATH => copy_tab_path(self, self.active),
            IDM_FILE_OPEN_FOLDER => open_tab_folder(self, self.active),
            IDM_FILE_MOVE_TAB_NEW_WINDOW => open_tab_in_new_window(self, self.active),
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
                    if !copy_text_to_clipboard(self.hwnd, &self.tab().text) {
                        self.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
                        self.invalidate();
                    }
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
            IDM_EDIT_CLEAN_AI => clean_active_tab_ai_output(self),
            IDM_EDIT_FORMAT_JSON => pretty_print_active_json(self),
            IDM_EDIT_COMMAND_PALETTE => show_command_palette(self),
            IDM_EDIT_DUPLICATE_LINE => run_text_action(self, TextAction::DuplicateLine),
            IDM_EDIT_MOVE_LINE_UP => run_text_action(self, TextAction::MoveLineUp),
            IDM_EDIT_MOVE_LINE_DOWN => run_text_action(self, TextAction::MoveLineDown),
            IDM_EDIT_SORT_ASC => run_text_action(self, TextAction::SortAsc),
            IDM_EDIT_SORT_DESC => run_text_action(self, TextAction::SortDesc),
            IDM_EDIT_DEDUPE_LINES => run_text_action(self, TextAction::DedupeLines),
            IDM_EDIT_TRIM_TRAILING => run_text_action(self, TextAction::TrimTrailing),
            IDM_EDIT_REMOVE_EMPTY => run_text_action(self, TextAction::RemoveEmptyLines),
            IDM_EDIT_CASE_UPPER => run_text_action(self, TextAction::CaseUpper),
            IDM_EDIT_CASE_LOWER => run_text_action(self, TextAction::CaseLower),
            IDM_EDIT_CASE_TITLE => run_text_action(self, TextAction::CaseTitle),
            IDM_EDIT_MD_BOLD => run_text_action(self, TextAction::MdBold),
            IDM_EDIT_MD_ITALIC => run_text_action(self, TextAction::MdItalic),
            IDM_EDIT_MD_CODE => run_text_action(self, TextAction::MdCode),
            IDM_EDIT_READ_ONLY => toggle_read_only(self),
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
            IDC_MATCH_CASE | IDC_WRAP_AROUND | IDC_FIND_REGEX | IDC_FIND_EXTENDED => {
                self.run_find(true)
            }
            IDC_FIND_CLOSE => {
                self.find_bar.close();
                self.layout_children();
                let target =
                    if self.settings.reader_mode != ReaderMode::Reader && !self.editor.is_null() {
                        self.editor
                    } else {
                        self.hwnd
                    };
                unsafe {
                    SetFocus(target);
                }
                self.invalidate();
            }
            IDM_EDIT_GOTO => show_goto_line_dialog(self),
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
            IDM_VIEW_FOLLOW_TAIL => toggle_follow_tail(self),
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
}
