//! Extracted `AppState` editor creation, word-wrap toggle, caret polling, tooltip,
//! and menu-check synchronization helpers for `src/win32/app.rs`.

use windows_sys::Win32::Foundation::WPARAM;
use windows_sys::Win32::UI::Controls::{EM_LINEFROMCHAR, EM_LINEINDEX};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyWindow, SendMessageW};

use notezero::core::settings::ReaderMode;

use crate::win32::dialogs::update_tooltip_text;
use crate::win32::large_file::resolve_caret_byte_mode;
use crate::win32::menu::MenuTabState;
use crate::win32::theme::apply_control_theme;

use super::AppState;

/// Converts raw Win32 `EM_LINEFROMCHAR` / `EM_LINEINDEX` responses into 1-based `(line, col)`.
#[inline]
pub(super) fn compute_editor_line_col_1based(
    line_0: isize,
    u16_pos: u32,
    line_start: isize,
) -> (usize, usize) {
    let line = (line_0.max(0) as usize) + 1;
    let col = ((u16_pos as isize) - line_start).max(0) as usize + 1;
    (line, col)
}

impl AppState {
    pub(super) fn create_editor(&mut self) {
        let (hwnd, is_rich) = crate::win32::source_highlight::create_win32_editor(
            self.hwnd,
            self.hinst,
            self.settings.word_wrap,
            self.editor_font,
            &self.palette,
        );
        self.editor = hwnd;
        self.is_richedit = is_rich;
        self.syntax_applied = false;
        self.md_live_focus = None;
        self.bracket_pair_u16 = None;
        apply_control_theme(self.editor, self.palette.dark);
        self.apply_editor_margins();
    }

    pub(crate) fn update_tooltip(&mut self, text: Option<String>) {
        if self.tooltip_hwnd.is_null() {
            return;
        }
        let next = text.unwrap_or_default();
        if next == self.last_tooltip {
            return;
        }
        self.last_tooltip = next;
        update_tooltip_text(self.hwnd, self.tooltip_hwnd, &self.last_tooltip);
    }

    pub(crate) fn toggle_word_wrap(&mut self) {
        self.sync_from_editor();
        let saved_cursor = self.tab().cursor_byte;
        self.settings.word_wrap = !self.settings.word_wrap;
        unsafe {
            if !self.editor.is_null() {
                DestroyWindow(self.editor);
            }
        }
        self.create_editor();
        self.load_active_tab_into_editor();
        self.set_editor_selection(saved_cursor, saved_cursor);
        self.refresh_menus();
        self.layout_children();
        self.invalidate();
    }

    /// Queries Win32 `EDIT` for the 1-based `(line, col)` of `u16_pos` in $O(1)$ without
    /// copying or scanning the document buffer.
    pub(crate) fn editor_line_col(&self, u16_pos: u32) -> (usize, usize) {
        if self.editor.is_null() {
            return (1, 1);
        }
        let line_0 = unsafe { SendMessageW(self.editor, EM_LINEFROMCHAR, u16_pos as WPARAM, 0) };
        let line_start = unsafe { SendMessageW(self.editor, EM_LINEINDEX, line_0 as WPARAM, 0) };
        compute_editor_line_col_1based(line_0, u16_pos, line_start)
    }

    /// Reads the `EDIT` control caret offset and updates `tab.cursor_line`/`cursor_col` in O(1)
    /// without copying text (Break-UI #16). Returns `true` if the caret moved.
    pub(crate) fn poll_editor_caret(&mut self) -> bool {
        if self.editor.is_null() || self.settings.reader_mode == ReaderMode::Reader {
            return false;
        }
        let (start_u16, end_u16) = crate::win32::modal_util::editor_get_sel_u32(self.editor);
        if (start_u16, end_u16) == self.last_sel_range {
            return false;
        }
        self.last_sel_range = (start_u16, end_u16);
        let hint_changed =
            crate::win32::secret_ui::update_selection_inspector(self, start_u16, end_u16);
        let (line, col) = self.editor_line_col(start_u16);
        let is_rich = self.is_richedit;
        let tab = self.tab_mut();
        let moved = tab.cursor_line != line || tab.cursor_col != col;
        tab.cursor_line = line;
        tab.cursor_col = col;
        let mut changed = moved;
        let byte_pos = resolve_caret_byte_mode(
            &tab.text,
            start_u16 as usize,
            line,
            col,
            moved,
            tab.cursor_byte,
            is_rich,
        );
        if tab.cursor_byte != byte_pos {
            tab.cursor_byte = byte_pos;
            changed = true;
        }
        if changed {
            crate::win32::source_highlight::update_win32_bracket_highlight(self);
            crate::win32::focus_ui::center_editor_typewriter(self);
            crate::win32::focus_ui::update_focus_overlays(self);
        } else if self.md_live_focus.is_some() {
            crate::win32::source_highlight::update_win32_bracket_highlight(self);
        }
        changed || hint_changed
    }

    #[inline(never)]
    pub(crate) fn refresh_menus(&self) {
        let t = self.tab();
        self.popup_menus.sync_checks(
            &self.settings,
            MenuTabState {
                enc: t.encoding,
                eol: t.line_ending,
                has_path: t.path.is_some(),
                follow_tail: t.follow_tail,
                read_only: t.read_only,
                has_closed_tabs: !self.closed_tabs.is_empty(),
                focus_mode: self.focus.focus_enabled,
                typewriter_mode: self.focus.typewriter_enabled,
                macro_recording: self.parity.macro_recorder.is_recording(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::compute_editor_line_col_1based;

    #[test]
    fn rule_158_win32_editor_line_col_1based_clamps_negative_and_utf16_offsets() {
        assert_eq!(compute_editor_line_col_1based(0, 0, 0), (1, 1));
        assert_eq!(compute_editor_line_col_1based(2, 15, 10), (3, 6));
        assert_eq!(compute_editor_line_col_1based(-1, 0, 0), (1, 1));
        assert_eq!(compute_editor_line_col_1based(4, 3, 10), (5, 1));
        assert_eq!(compute_editor_line_col_1based(0, 5, -1), (1, 7));
    }
}
