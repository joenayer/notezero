//! Win32 editor notifications (`EN_VSCROLL`, `EN_CHANGE`), Find execution, and selection helpers.

use windows_sys::Win32::UI::Controls::EM_GETMODIFY;
use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, SetTimer, EN_CHANGE, EN_VSCROLL};

use notezero::core::search::{find_next_mode, find_prev_mode};
use notezero::core::settings::ReaderMode;

use crate::win32::agent_ui::scroll_reader_to_find_match;
use crate::win32::app::{AppState, TIMER_LARGE_EDIT_SYNC};
use crate::win32::app_events::ensure_editor_hydrated_to;
use crate::win32::commands_file::utf8_lf_to_utf16_crlf;
use crate::win32::focus_ui::{center_editor_typewriter, update_focus_overlays};
use crate::win32::large_file::is_large_file;
use crate::win32::modal_util::editor_set_sel_scroll;
use crate::win32::parity_features::{mark_content_edited, sync_editor_to_reader};
use crate::win32::{IDC_EDITOR, IDC_FIND_INPUT};

impl AppState {
    #[inline(never)]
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
        editor_set_sel_scroll(self.editor, s, e as isize);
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

    pub(crate) fn handle_editor_notification(&mut self, cmd_id: usize, notify: u16) -> bool {
        if cmd_id == IDC_EDITOR && notify == EN_VSCROLL as u16 {
            sync_editor_to_reader(self);
            update_focus_overlays(self);
            if self.settings.show_line_numbers || !self.tab().bookmarks.is_empty() {
                self.invalidate();
            }
            return true;
        }
        if cmd_id == IDC_EDITOR && notify == EN_CHANGE as u16 && !self.suppress_change {
            if is_large_file(self.tab().text.len())
                && self.settings.reader_mode == ReaderMode::Source
            {
                let modified = unsafe { SendMessageW(self.editor, EM_GETMODIFY, 0, 0) } != 0;
                if !modified {
                    return true;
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
                return true;
            }
            self.sync_from_editor();
            crate::win32::source_highlight::apply_win32_live_syntax(self);
            center_editor_typewriter(self);
            update_focus_overlays(self);
            crate::win32::find_bar::refresh_badge(self);
            self.update_window_title();
            self.invalidate();
            return true;
        }
        if cmd_id == IDC_FIND_INPUT && notify == EN_CHANGE as u16 {
            crate::win32::find_bar::refresh_badge(self);
            self.invalidate();
            return true;
        }
        false
    }
}
