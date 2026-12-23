//! Command dispatch, Find/Replace actions, and editor navigation for `AppState`.

use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::UI::Controls::{EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL, EM_UNDO};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SendMessageW, SetTimer, EN_CHANGE, EN_VSCROLL, WM_CLEAR, WM_CLOSE, WM_COPY, WM_CUT,
};

use notezero::core::encoding::{compute_stats, convert_line_ending, Encoding, LineEnding};
use notezero::core::reader::{
    clean_llm_paste, detect_format, export_html_with_palette, export_pdf_with_base,
    extract_outline, Document,
};
use notezero::core::search::{find_next_mode, find_prev_mode};
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};

use crate::win32::agent_ui::{
    clean_active_tab_ai_output, pretty_print_active_json, reopen_closed_tab,
    scroll_reader_to_find_match, toggle_follow_tail,
};
use crate::win32::app::{
    AppState, StatusNotice, TabState, LARGE_FILE_THRESHOLD, TIMER_LARGE_EDIT_SYNC,
};
use crate::win32::app_events::{ensure_editor_hydrated, ensure_editor_hydrated_to};
use crate::win32::bookmarks_ui::{
    clear_bookmarks, copy_bookmarks, cut_bookmarks, delete_bookmarks, invert_bookmarks,
    jump_bookmark, toggle_bookmark_current_line,
};
use crate::win32::commands_file::{copy_text_to_clipboard, read_text_from_clipboard};
pub(crate) use crate::win32::commands_file::{read_edit_text_lf, utf8_lf_to_utf16_crlf};
use crate::win32::compare_ui::{
    exit_compare_or_clone, jump_diff_hunk, start_clone_other_view, start_compare_tabs,
};
use crate::win32::dialogs::{
    choose_font_dialog, format_local_timestamp, open_file_dialog, save_file_dialog, show_info,
};
use crate::win32::find_in_files_dialog::show_find_in_files_dialog;
use crate::win32::focus_ui::{
    center_editor_typewriter, toggle_focus_mode, toggle_typewriter_mode, update_focus_overlays,
};
use crate::win32::goto_dialog::show_goto_line_dialog;
use crate::win32::large_file::{is_large_file, parse_reader_document_cached_opts};
use crate::win32::macro_ui::{
    load_macro_dialog, playback_macro, record_macro_step, save_macro_dialog, toggle_macro_recording,
};
use crate::win32::multicursor_ui::{
    add_caret_vertical, clear_multicursor_ui, copy_column_block_ui, paste_column_block_ui,
};
use crate::win32::palette_dialog::show_command_palette;
use crate::win32::parity_features::{
    compare_active_tab_with_disk, mark_content_edited, print_active_tab, sync_editor_to_reader,
    toggle_auto_save, toggle_sync_scroll,
};
use crate::win32::settings_dialog::show_settings_dialog;
use crate::win32::text_actions::{
    close_other_tabs, close_tabs_to_right, copy_tab_path, open_tab_folder, open_tab_in_new_window,
    reject_if_read_only, run_replace_all_guarded, run_replace_next_guarded, run_text_action,
    toggle_read_only, TextAction,
};
use crate::win32::*;
use notezero::core::mcp_jail::atomic_write_export_file;

impl TabState {
    pub(crate) fn reparse(&mut self, parse_now: bool) {
        self.format = detect_format(self.path.as_deref(), &self.text);
        self.stats = compute_stats(&self.text);
        self.doc_gen = self.doc_gen.wrapping_add(1);
        self.reader.invalidate_layout();
        if parse_now {
            let mask = !self.reader.unmask_secrets;
            let p = &mut self.reader.ast_cache;
            let parsed =
                parse_reader_document_cached_opts(p, &self.text, self.path.as_deref(), mask);
            self.outline = extract_outline(&parsed);
            self.doc = Some(parsed);
        } else {
            self.doc = None;
            self.outline.clear();
        }
    }

    pub(crate) fn ensure_doc(&mut self) -> &Document {
        if self.doc.is_none() {
            let mask = !self.reader.unmask_secrets;
            let p = &mut self.reader.ast_cache;
            let parsed =
                parse_reader_document_cached_opts(p, &self.text, self.path.as_deref(), mask);
            self.format = parsed.format;
            self.outline = extract_outline(&parsed);
            self.doc_gen = self.doc_gen.wrapping_add(1);
            self.reader.invalidate_layout();
            return self.doc.insert(parsed);
        }
        self.doc.get_or_insert_with(|| Document {
            format: self.format,
            blocks: Vec::new(),
        })
    }
}

impl AppState {
    pub(crate) fn set_editor_selection(&mut self, start_lf: usize, end_lf: usize) {
        ensure_editor_hydrated_to(self, end_lf);
        let text = &self.tab().text;
        let (s, e) = if self.is_richedit {
            (
                notezero::core::code_assist::utf8_lf_to_utf16_single_nl(text, start_lf),
                notezero::core::code_assist::utf8_lf_to_utf16_single_nl(text, end_lf),
            )
        } else {
            (
                utf8_lf_to_utf16_crlf(text, start_lf),
                utf8_lf_to_utf16_crlf(text, end_lf),
            )
        };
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
            self.find_bar.set_match_badge(0, 0, false, false);
            self.invalidate();
            return;
        }
        if self.settings.reader_mode == ReaderMode::Reader {
            if let Some((cur, total)) =
                scroll_reader_to_find_match(self, &query, opts.case_sensitive, forward)
            {
                self.find_bar.set_match_badge(cur, total, false, true);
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
        }
        crate::win32::find_bar::refresh_badge(self);
        self.invalidate();
    }

    pub(crate) fn run_replace_next(&mut self) {
        run_replace_next_guarded(self);
    }

    pub(crate) fn run_replace_all(&mut self) {
        run_replace_all_guarded(self);
    }

    pub(crate) fn handle_command(&mut self, cmd_id: usize, notify: u16) {
        if cmd_id == IDC_EDITOR && notify == EN_VSCROLL as u16 {
            sync_editor_to_reader(self);
            update_focus_overlays(self);
            if self.settings.show_line_numbers || !self.tab().bookmarks.is_empty() {
                self.invalidate();
            }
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
            crate::win32::source_highlight::apply_win32_live_syntax(self);
            center_editor_typewriter(self);
            update_focus_overlays(self);
            crate::win32::find_bar::refresh_badge(self);
            self.update_window_title();
            self.invalidate();
            return;
        }
        if cmd_id == IDC_FIND_INPUT && notify == EN_CHANGE as u16 {
            crate::win32::find_bar::refresh_badge(self);
            self.invalidate();
            return;
        }

        if let Some(act) = text_action_for_cmd(cmd_id) {
            run_text_action(self, act);
            return;
        }

        match cmd_id {
            IDM_FILE_NEW_TAB => self.new_tab(),
            IDM_FILE_NEW_WINDOW => {
                let _ = text_actions::spawn_self_window(self.hwnd, None);
            }
            IDM_FILE_OPEN => {
                if let Some(p) = open_file_dialog(self.hwnd) {
                    self.open_file_async(&p, None);
                }
            }
            IDM_FILE_SAVE | IDM_FILE_SAVE_AS => {
                self.save_tab(self.active, cmd_id == IDM_FILE_SAVE_AS);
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
            IDM_FILE_EXPORT_HTML | IDM_FILE_EXPORT_PDF => {
                self.sync_from_editor();
                let is_pdf = cmd_id == IDM_FILE_EXPORT_PDF;
                let ext = if is_pdf { "pdf" } else { "html" };
                let default_name = format!("{}.{ext}", self.tab().title);
                let picked = if is_pdf {
                    super::dialogs::save_pdf_dialog(self.hwnd, &default_name)
                } else {
                    save_file_dialog(self.hwnd, &default_name, true)
                };
                if let Some(out_path) = picked {
                    let (title, semantic, doc_path) = (
                        self.tab().title.clone(),
                        self.palette.semantic,
                        self.tab().path.clone(),
                    );
                    let doc = self.tab_mut().ensure_doc();
                    let bytes = if is_pdf {
                        export_pdf_with_base(doc, &title, doc_path.as_deref())
                    } else {
                        export_html_with_palette(doc, &title, &semantic).into_bytes()
                    };
                    if let Err(err) = atomic_write_export_file(out_path.as_ref(), &bytes) {
                        show_info(self.hwnd, "Export Failed", &err.to_string());
                    }
                }
            }
            IDM_FILE_CLOSE_TAB => {
                let _ = self.close_tab(self.active);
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
                if reject_if_read_only(self) {
                    return;
                }
                if let Some(prev) = self.tab_mut().undo.undo().map(str::to_owned) {
                    self.apply_undo_snapshot(prev);
                } else if self.tab().undo.is_budget_exceeded() {
                    self.status_notice =
                        Some(StatusNotice::warn("Undo unavailable for files over 16 MB"));
                    self.invalidate();
                } else if self.tab().text.len() > LARGE_FILE_THRESHOLD {
                    unsafe {
                        SendMessageW(self.editor, EM_UNDO, 0, 0);
                    }
                }
            }
            IDM_EDIT_REDO => {
                if reject_if_read_only(self) {
                    return;
                }
                if let Some(next) = self.tab_mut().undo.redo().map(str::to_owned) {
                    self.apply_undo_snapshot(next);
                }
            }
            IDM_EDIT_CUT | IDM_EDIT_DELETE => unsafe {
                let msg = if cmd_id == IDM_EDIT_CUT { WM_CUT } else { WM_CLEAR };
                SendMessageW(self.editor, msg, 0, 0);
            },
            IDM_EDIT_COPY => {
                if self.settings.reader_mode == ReaderMode::Reader {
                    if !copy_text_to_clipboard(self.hwnd, &self.tab().text) {
                        self.notify_str("Clipboard busy — try again", true);
                    }
                } else {
                    unsafe {
                        SendMessageW(self.editor, WM_COPY, 0, 0);
                    }
                }
            }
            IDM_EDIT_COPY_RICH => self.copy_rich_text(),
            IDM_EDIT_COPY_REDACTED => crate::win32::secret_ui::copy_redacted_active_tab(self),
            IDM_EDIT_PASTE => {
                if !crate::win32::reader_image::try_paste_win32_clipboard_image(self) {
                    crate::win32::source_highlight::paste_plain_text(self.editor, self.is_richedit);
                }
            }
            IDM_EDIT_CLEAN_AI => {
                clean_active_tab_ai_output(self);
                record_macro_step(self, notezero::core::macros::MacroStep::CleanAi);
            }
            IDM_EDIT_FORMAT_JSON => {
                pretty_print_active_json(self);
                record_macro_step(self, notezero::core::macros::MacroStep::FormatJson);
            }
            IDM_EDIT_COMMAND_PALETTE => show_command_palette(self),
            IDM_EDIT_MD_INSERT_TABLE | IDM_EDIT_MD_FORMAT_TABLE | IDM_EDIT_MD_TABLE_ALIGN => {
                crate::win32::md_live_win32::run_win32_table_command(self, cmd_id);
            }
            IDM_EDIT_READ_ONLY => toggle_read_only(self),
            IDM_EDIT_PASTE_CLEAN => {
                if reject_if_read_only(self) {
                    return;
                }
                if let Some(clip) = read_text_from_clipboard(self.hwnd) {
                    let cleaned = convert_line_ending(&clean_llm_paste(&clip), LineEnding::Crlf);
                    let w = to_wide(&cleaned);
                    unsafe {
                        SendMessageW(self.editor, EM_REPLACESEL, 1, w.as_ptr() as LPARAM);
                    }
                }
            }
            IDM_EDIT_FIND | IDM_EDIT_REPLACE => {
                self.find_bar.open(cmd_id == IDM_EDIT_REPLACE);
                self.layout_children();
                crate::win32::find_bar::refresh_badge(self);
                self.invalidate();
            }
            IDM_EDIT_FIND_NEXT | IDC_FIND_NEXT => self.run_find(true),
            IDM_EDIT_FIND_PREV | IDC_FIND_PREV => self.run_find(false),
            IDC_REPLACE_NEXT => self.run_replace_next(),
            IDC_REPLACE_ALL => self.run_replace_all(),
            IDC_MATCH_CASE
            | IDC_WHOLE_WORD
            | IDC_WRAP_AROUND
            | IDC_FIND_REGEX
            | IDC_FIND_EXTENDED => self.run_find(true),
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
                if reject_if_read_only(self) {
                    return;
                }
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
            IDM_VIEW_ZOOM_IN | IDM_VIEW_ZOOM_OUT | IDM_VIEW_ZOOM_RESET => {
                self.settings.zoom_percent = match cmd_id {
                    IDM_VIEW_ZOOM_IN => (self.settings.zoom_percent + 10).min(500),
                    IDM_VIEW_ZOOM_OUT => (self.settings.zoom_percent - 10).max(25),
                    _ => 100,
                };
                self.rebuild_fonts_and_brushes();
                self.invalidate();
            }
            IDM_VIEW_STATUS_BAR | IDM_VIEW_LINE_NUMBERS => {
                if cmd_id == IDM_VIEW_STATUS_BAR {
                    self.settings.status_bar = !self.settings.status_bar;
                } else {
                    self.settings.show_line_numbers = !self.settings.show_line_numbers;
                }
                self.refresh_menus();
                self.layout_children();
                self.invalidate();
            }
            IDM_VIEW_WORD_WRAP => self.toggle_word_wrap(),
            IDM_VIEW_SYNC_SCROLL => toggle_sync_scroll(self),
            IDM_VIEW_FOCUS_MODE => toggle_focus_mode(self),
            IDM_VIEW_TYPEWRITER_MODE => toggle_typewriter_mode(self),
            IDM_VIEW_FOLLOW_TAIL => toggle_follow_tail(self),
            IDM_EDIT_FIND_IN_FILES => show_find_in_files_dialog(self),
            IDM_BOOKMARK_TOGGLE => toggle_bookmark_current_line(self),
            IDM_BOOKMARK_NEXT => jump_bookmark(self, true),
            IDM_BOOKMARK_PREV => jump_bookmark(self, false),
            IDM_BOOKMARK_CLEAR => clear_bookmarks(self),
            IDM_BOOKMARK_INVERT => invert_bookmarks(self),
            IDM_BOOKMARK_COPY => copy_bookmarks(self),
            IDM_BOOKMARK_CUT => cut_bookmarks(self),
            IDM_BOOKMARK_DELETE | IDM_BOOKMARK_DELETE_UNBOOKMARKED => {
                let unbm = cmd_id == IDM_BOOKMARK_DELETE_UNBOOKMARKED;
                delete_bookmarks(self, unbm);
                use notezero::core::macros::MacroStep;
                let step = if unbm {
                    MacroStep::DeleteUnbookmarkedLines
                } else {
                    MacroStep::DeleteBookmarkedLines
                };
                record_macro_step(self, step);
            }
            IDM_MACRO_TOGGLE_RECORD => toggle_macro_recording(self),
            IDM_MACRO_PLAYBACK => playback_macro(self),
            IDM_MACRO_SAVE => save_macro_dialog(self),
            IDM_MACRO_LOAD => load_macro_dialog(self),
            IDM_MC_ADD_BELOW => add_caret_vertical(self, true),
            IDM_MC_ADD_ABOVE => add_caret_vertical(self, false),
            IDM_MC_COPY_COLUMN => copy_column_block_ui(self),
            IDM_MC_PASTE_COLUMN => paste_column_block_ui(self),
            IDM_MC_CLEAR => clear_multicursor_ui(self),
            IDM_VIEW_COMPARE_TABS => start_compare_tabs(self),
            IDM_VIEW_CLONE_OTHER_VIEW => start_clone_other_view(self),
            IDM_VIEW_DIFF_NEXT => jump_diff_hunk(self, true),
            IDM_VIEW_DIFF_PREV => jump_diff_hunk(self, false),
            IDM_VIEW_EXIT_COMPARE => exit_compare_or_clone(self),
            IDM_FILE_OPEN_WORKSPACE => crate::win32::workspace_ui::open_workspace_folder(self),
            IDM_FILE_QUICK_OPEN => crate::win32::workspace_ui::open_quick_open_dialog(self),
            IDM_FILE_ZERO_PROMPT_SESSION => {
                self.settings.zero_prompt_session = !self.settings.zero_prompt_session;
                self.refresh_menus();
            }
            IDM_VIEW_WORKSPACE_TREE => crate::win32::workspace_ui::toggle_workspace_tree(self),
            IDM_EDIT_SPELLCHECK => crate::win32::spellcheck_com::run_spellcheck_active_tab(self),
            IDM_EDIT_TOGGLE_SPELLCHECK => crate::win32::spellcheck_com::toggle_spellcheck(self),
            IDM_VIEW_MODE_READER | IDM_VIEW_MODE_SPLIT | IDM_VIEW_MODE_SOURCE => {
                self.set_reader_mode(match cmd_id {
                    IDM_VIEW_MODE_READER => ReaderMode::Reader,
                    IDM_VIEW_MODE_SPLIT => ReaderMode::Split,
                    _ => ReaderMode::Source,
                });
            }
            IDM_VIEW_THEME_SYSTEM
            | IDM_VIEW_THEME_LIGHT
            | IDM_VIEW_THEME_DARK
            | IDM_VIEW_THEME_PAPER => {
                self.apply_theme(match cmd_id {
                    IDM_VIEW_THEME_SYSTEM => ThemeMode::System,
                    IDM_VIEW_THEME_LIGHT => ThemeMode::Light,
                    IDM_VIEW_THEME_DARK => ThemeMode::Dark,
                    _ => ThemeMode::Paper,
                });
            }
            IDM_VIEW_ACCENT_SYSTEM | IDM_VIEW_ACCENT_PRESET => {
                self.apply_accent_mode(if cmd_id == IDM_VIEW_ACCENT_SYSTEM {
                    AccentMode::System
                } else {
                    AccentMode::Preset
                });
            }
            IDM_VIEW_OUTLINE => self.toggle_outline(),
            IDM_VIEW_FOLD_TOGGLE => crate::win32::fold_ui::toggle_fold_at_caret(self),
            IDM_VIEW_FOLD_ALL => crate::win32::fold_ui::fold_all_regions(self),
            IDM_VIEW_UNFOLD_ALL => crate::win32::fold_ui::unfold_all_regions(self),
            IDM_VIEW_MASK_SECRETS => crate::win32::secret_ui::toggle_mask_secrets(self),
            IDM_VIEW_NEXT_TAB | IDM_VIEW_PREV_TAB => {
                let len = self.tabs.len();
                let next = if cmd_id == IDM_VIEW_NEXT_TAB {
                    (self.active + 1) % len
                } else {
                    (self.active + len - 1) % len
                };
                self.select_tab(next);
            }
            IDM_ENC_UTF8 | IDM_ENC_UTF8_BOM | IDM_ENC_UTF16_LE | IDM_ENC_UTF16_BE
            | IDM_ENC_ANSI => {
                self.tab_mut().encoding = match cmd_id {
                    IDM_ENC_UTF8 => Encoding::Utf8,
                    IDM_ENC_UTF8_BOM => Encoding::Utf8Bom,
                    IDM_ENC_UTF16_LE => Encoding::Utf16Le,
                    IDM_ENC_UTF16_BE => Encoding::Utf16Be,
                    _ => Encoding::Ansi,
                };
                self.mark_tab_meta_dirty();
            }
            IDM_EOL_CRLF | IDM_EOL_LF | IDM_EOL_CR => {
                self.tab_mut().line_ending = match cmd_id {
                    IDM_EOL_CRLF => LineEnding::Crlf,
                    IDM_EOL_LF => LineEnding::Lf,
                    _ => LineEnding::Cr,
                };
                self.mark_tab_meta_dirty();
            }
            IDM_HELP_ABOUT => show_info(
                self.hwnd,
                "About NoteZero",
                concat!("NoteZero ", env!("CARGO_PKG_VERSION"), "\nSub-1 MiB native Rust + Win32 Notepad & 19-Format Reader — zero bloat, zero Electron, zero telemetry."),
            ),
            _ => {}
        }
    }

    fn apply_undo_snapshot(&mut self, text: String) {
        let parse_now = self.settings.reader_mode != ReaderMode::Source;
        let tab = self.tab_mut();
        tab.text = text;
        tab.dirty = !tab.undo.is_at_saved();
        tab.reparse(parse_now);
        crate::win32::fold_ui::reconcile_active_tab_folds(self);
        self.load_active_tab_into_editor();
        self.invalidate();
    }

    pub(crate) fn toggle_outline(&mut self) {
        self.settings.show_outline = !self.settings.show_outline;
        self.refresh_menus();
        self.layout_children();
        self.invalidate();
    }

    fn mark_tab_meta_dirty(&mut self) {
        self.tab_mut().dirty = true;
        self.refresh_menus();
        self.update_window_title();
        self.invalidate();
    }
}

fn text_action_for_cmd(cmd_id: usize) -> Option<TextAction> {
    Some(match cmd_id {
        IDM_EDIT_DUPLICATE_LINE => TextAction::DuplicateLine,
        IDM_EDIT_MOVE_LINE_UP => TextAction::MoveLineUp,
        IDM_EDIT_MOVE_LINE_DOWN => TextAction::MoveLineDown,
        IDM_EDIT_SORT_ASC => TextAction::SortAsc,
        IDM_EDIT_SORT_DESC => TextAction::SortDesc,
        IDM_EDIT_DEDUPE_LINES => TextAction::DedupeLines,
        IDM_EDIT_TRIM_TRAILING => TextAction::TrimTrailing,
        IDM_EDIT_REMOVE_EMPTY => TextAction::RemoveEmptyLines,
        IDM_EDIT_CASE_UPPER => TextAction::CaseUpper,
        IDM_EDIT_CASE_LOWER => TextAction::CaseLower,
        IDM_EDIT_CASE_TITLE => TextAction::CaseTitle,
        IDM_EDIT_MD_BOLD => TextAction::MdBold,
        IDM_EDIT_MD_ITALIC => TextAction::MdItalic,
        IDM_EDIT_MD_CODE => TextAction::MdCode,
        _ => return None,
    })
}
