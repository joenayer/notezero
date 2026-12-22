//! Inline Find & Replace bar with DPI-scaled responsive compact labels (Break-UI #2),
//! DarkMode_Explorer theming, Match Case, Wrap Around, and live match counter.

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, InvalidateRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, HDC, HFONT, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{BST_CHECKED, EM_SETSEL};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SetFocus, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, GetWindowTextLengthW, GetWindowTextW, MoveWindow,
    SendMessageW, ShowWindow, TranslateMessage, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX,
    BS_PUSHBUTTON, ES_AUTOHSCROLL, HMENU, MSG, SW_HIDE, SW_SHOW, WM_KEYDOWN, WM_SETFONT, WS_BORDER,
    WS_CHILD, WS_TABSTOP,
};

use crate::win32::fluent_draw::fill_and_stroke_round_rect;
use crate::win32::theme::{apply_control_theme, Palette, UiFonts};
use crate::win32::{
    from_wide, to_wide, IDC_FIND_CLOSE, IDC_FIND_COUNT, IDC_FIND_EXTENDED, IDC_FIND_INPUT,
    IDC_FIND_NEXT, IDC_FIND_PREV, IDC_FIND_REGEX, IDC_MATCH_CASE, IDC_REPLACE_ALL,
    IDC_REPLACE_INPUT, IDC_REPLACE_NEXT, IDC_WHOLE_WORD, IDC_WRAP_AROUND,
};
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::search::{
    format_match_badge, match_summary_capped, SearchMode, SearchOptions, MAX_LIVE_MATCH_BADGE,
};

const EM_SETCUEBANNER: u32 = 0x1501;
const SS_CENTERIMAGE: u32 = 0x0200;

#[derive(Clone, PartialEq, Eq)]
struct BadgeCache {
    tab_idx: usize,
    doc_gen: u64,
    cursor_byte: usize,
    query: String,
    case_sensitive: bool,
    whole_word: bool,
    mode: SearchMode,
}

pub struct FindBar {
    pub visible: bool,
    pub show_replace: bool,
    pub find_edit: HWND,
    pub replace_edit: HWND,
    pub btn_next: HWND,
    pub btn_prev: HWND,
    pub btn_replace: HWND,
    pub btn_replace_all: HWND,
    pub chk_case: HWND,
    pub chk_whole_word: HWND,
    pub chk_wrap: HWND,
    pub chk_regex: HWND,
    pub chk_extended: HWND,
    pub btn_close: HWND,
    pub lbl_count: HWND,
    badge_rect: RECT,
    badge_text: String,
    badge_zero: bool,
    badge_cache: Option<BadgeCache>,
}

impl FindBar {
    pub fn create(parent: HWND, hinst: HINSTANCE, ui_font: HFONT, is_dark: bool) -> Self {
        let edit_cls = to_wide("EDIT");
        let btn_cls = to_wide("BUTTON");
        let static_cls = to_wide("STATIC");

        let make = |cls: &[u16], text: &str, style: u32, id: usize| -> HWND {
            let tw = to_wide(text);
            let h = unsafe {
                CreateWindowExW(
                    0,
                    cls.as_ptr(),
                    tw.as_ptr(),
                    style,
                    0,
                    0,
                    10,
                    10,
                    parent,
                    id as HMENU,
                    hinst,
                    std::ptr::null(),
                )
            };
            if !h.is_null() {
                if !ui_font.is_null() {
                    unsafe {
                        SendMessageW(h, WM_SETFONT, ui_font as WPARAM, 1 as LPARAM);
                    }
                }
                apply_control_theme(h, is_dark);
            }
            h
        };

        let s_edit = WS_CHILD | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32;
        let s_btn = WS_CHILD | WS_TABSTOP | BS_PUSHBUTTON as u32;
        let s_chk = WS_CHILD | WS_TABSTOP | BS_AUTOCHECKBOX as u32;
        let find_edit = make(&edit_cls, "", s_edit, IDC_FIND_INPUT);
        let replace_edit = make(&edit_cls, "", s_edit, IDC_REPLACE_INPUT);
        let btn_next = make(&btn_cls, "Next", s_btn, IDC_FIND_NEXT);
        let btn_prev = make(&btn_cls, "Prev", s_btn, IDC_FIND_PREV);
        let btn_replace = make(&btn_cls, "Replace", s_btn, IDC_REPLACE_NEXT);
        let btn_replace_all = make(&btn_cls, "All", s_btn, IDC_REPLACE_ALL);
        let chk_case = make(&btn_cls, "Aa", s_chk, IDC_MATCH_CASE);
        let chk_whole_word = make(&btn_cls, "Word", s_chk, IDC_WHOLE_WORD);
        let chk_wrap = make(&btn_cls, "Wrap", s_chk, IDC_WRAP_AROUND);
        let chk_regex = make(&btn_cls, ".*", s_chk, IDC_FIND_REGEX);
        let chk_extended = make(&btn_cls, "\\n", s_chk, IDC_FIND_EXTENDED);
        let btn_close = make(&btn_cls, "×", s_btn, IDC_FIND_CLOSE);
        let lbl_count = make(&static_cls, "", WS_CHILD | SS_CENTERIMAGE, IDC_FIND_COUNT);

        let find_cue = to_wide("Find");
        let rep_cue = to_wide("Replace");
        unsafe {
            SendMessageW(find_edit, EM_SETCUEBANNER, 1, find_cue.as_ptr() as LPARAM);
            SendMessageW(replace_edit, EM_SETCUEBANNER, 1, rep_cue.as_ptr() as LPARAM);
            SendMessageW(chk_wrap, BM_SETCHECK, BST_CHECKED as WPARAM, 0);
        }

        Self {
            visible: false,
            show_replace: false,
            find_edit,
            replace_edit,
            btn_next,
            btn_prev,
            btn_replace,
            btn_replace_all,
            chk_case,
            chk_whole_word,
            chk_wrap,
            chk_regex,
            chk_extended,
            btn_close,
            lbl_count,
            badge_rect: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            badge_text: String::new(),
            badge_zero: false,
            badge_cache: None,
        }
    }

    fn all_controls(&self) -> [HWND; 13] {
        [
            self.find_edit,
            self.replace_edit,
            self.btn_next,
            self.btn_prev,
            self.btn_replace,
            self.btn_replace_all,
            self.chk_case,
            self.chk_whole_word,
            self.chk_wrap,
            self.chk_regex,
            self.chk_extended,
            self.btn_close,
            self.lbl_count,
        ]
    }

    pub fn apply_theme(&self, is_dark: bool) {
        for h in self.all_controls() {
            apply_control_theme(h, is_dark);
        }
    }

    pub fn update_font(&self, ui_font: HFONT) {
        if ui_font.is_null() {
            return;
        }
        unsafe {
            for h in self.all_controls() {
                if !h.is_null() {
                    SendMessageW(h, WM_SETFONT, ui_font as WPARAM, 1 as LPARAM);
                }
            }
        }
    }

    pub fn height(&self, metrics: &LayoutMetrics) -> i32 {
        if !self.visible {
            0
        } else if self.show_replace {
            metrics.find_bar_replace_h
        } else {
            metrics.find_bar_h
        }
    }

    pub fn open(&mut self, with_replace: bool) {
        self.visible = true;
        self.show_replace = with_replace;
        self.update_visibility();
        unsafe {
            SetFocus(self.find_edit);
        }
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.update_visibility();
    }

    pub fn update_visibility(&self) {
        let row1 = if self.visible { SW_SHOW } else { SW_HIDE };
        let row2 = if self.visible && self.show_replace {
            SW_SHOW
        } else {
            SW_HIDE
        };
        unsafe {
            for h in [
                self.find_edit,
                self.btn_next,
                self.btn_prev,
                self.chk_case,
                self.chk_whole_word,
                self.chk_wrap,
                self.chk_regex,
                self.chk_extended,
                self.btn_close,
            ] {
                ShowWindow(h, row1);
            }
            ShowWindow(self.lbl_count, SW_HIDE);
            for h in [self.replace_edit, self.btn_replace, self.btn_replace_all] {
                ShowWindow(h, row2);
            }
        }
    }

    /// Responsive DPI-scaled layout that stays overlap-free down to narrow 480–640dp windows.
    pub fn layout(&mut self, area: RECT, metrics: &LayoutMetrics) {
        if !self.visible {
            return;
        }
        let dpi = metrics.dpi;
        let w = (area.right - area.left).max(scale_dp(320, dpi));
        let h = scale_dp(28, dpi);
        let y1 = area.top + ((metrics.find_bar_h - h) / 2).max(scale_dp(4, dpi));
        let close_w = metrics.min_hit_target;
        let [pad_x, gap, input_w, badge_w, next_w, prev_w, case_w, word_w, wrap_w, mode_w] =
            compute_row1_widths(w, dpi, close_w);

        let mut x = area.left + pad_x;
        unsafe {
            MoveWindow(self.find_edit, x, y1, input_w, h, 1);
            x += input_w + gap;
            self.badge_rect = RECT {
                left: x,
                top: y1 + scale_dp(2, dpi),
                right: x + badge_w,
                bottom: y1 + h - scale_dp(2, dpi),
            };
            x += badge_w + gap;
            MoveWindow(self.btn_next, x, y1, next_w, h, 1);
            x += next_w + gap;
            MoveWindow(self.btn_prev, x, y1, prev_w, h, 1);
            x += prev_w + gap;
            MoveWindow(self.chk_case, x, y1, case_w, h, 1);
            x += case_w + gap;
            MoveWindow(self.chk_whole_word, x, y1, word_w, h, 1);
            x += word_w + gap;
            MoveWindow(self.chk_wrap, x, y1, wrap_w, h, 1);
            x += wrap_w + gap;
            MoveWindow(self.chk_regex, x, y1, mode_w, h, 1);
            x += mode_w + gap;
            MoveWindow(self.chk_extended, x, y1, mode_w, h, 1);
            let close_left = (area.right - pad_x - close_w).max(x + mode_w + gap);
            MoveWindow(self.btn_close, close_left, y1, close_w, h, 1);

            if self.show_replace {
                let row2_top = area.top + metrics.find_bar_h;
                let row2_h = (metrics.find_bar_replace_h - metrics.find_bar_h).max(h);
                let y2 = row2_top + ((row2_h - h) / 2).max(scale_dp(2, dpi));
                let rep_w = scale_dp(74, dpi);
                let all_w = scale_dp(52, dpi);
                let mut rx = area.left + pad_x;
                MoveWindow(self.replace_edit, rx, y2, input_w, h, 1);
                rx += input_w + gap;
                MoveWindow(self.btn_replace, rx, y2, rep_w, h, 1);
                rx += rep_w + gap;
                MoveWindow(self.btn_replace_all, rx, y2, all_w, h, 1);
            }
        }
    }

    pub fn query(&self) -> String {
        read_hwnd_text(self.find_edit)
    }

    pub fn replacement(&self) -> String {
        read_hwnd_text(self.replace_edit)
    }

    pub fn options(&self) -> SearchOptions {
        let case_sensitive =
            unsafe { SendMessageW(self.chk_case, BM_GETCHECK, 0, 0) } as u32 == BST_CHECKED;
        let whole_word =
            unsafe { SendMessageW(self.chk_whole_word, BM_GETCHECK, 0, 0) } as u32 == BST_CHECKED;
        let wrap_around =
            unsafe { SendMessageW(self.chk_wrap, BM_GETCHECK, 0, 0) } as u32 == BST_CHECKED;
        SearchOptions {
            case_sensitive,
            wrap_around,
            whole_word,
        }
    }

    pub fn mode(&self) -> SearchMode {
        let regex =
            unsafe { SendMessageW(self.chk_regex, BM_GETCHECK, 0, 0) } as u32 == BST_CHECKED;
        if regex {
            return SearchMode::Regex;
        }
        let extended =
            unsafe { SendMessageW(self.chk_extended, BM_GETCHECK, 0, 0) } as u32 == BST_CHECKED;
        if extended {
            SearchMode::Extended
        } else {
            SearchMode::Normal
        }
    }

    pub fn set_match_badge(&mut self, current: usize, total: usize, capped: bool, has_query: bool) {
        self.badge_text = format_match_badge(current, total, capped, has_query);
        self.badge_zero = has_query && total == 0 && !capped;
        self.badge_cache = None;
    }

    pub fn paint_badge(&self, hdc: HDC, palette: &Palette, ui_fonts: &UiFonts, dpi: u32) {
        if !self.visible || self.badge_text.is_empty() {
            return;
        }
        let r = self.badge_rect;
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        let (fill, stroke, fg) = if self.badge_zero {
            (
                palette.pill_err_bg,
                palette.alert_caution,
                palette.pill_err_fg,
            )
        } else {
            (
                palette.surface_subtle,
                palette.control_stroke,
                palette.text_muted,
            )
        };
        fill_and_stroke_round_rect(hdc, r, fill, stroke, scale_dp(4, dpi));
        let wide = to_wide(&self.badge_text);
        let mut tr = r;
        unsafe {
            let old_f = SelectObject(hdc, ui_fonts.small_semibold);
            SetBkMode(hdc, TRANSPARENT as i32);
            SetTextColor(hdc, fg);
            DrawTextW(
                hdc,
                wide.as_ptr(),
                (wide.len().saturating_sub(1)) as i32,
                &mut tr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            SelectObject(hdc, old_f);
        }
    }

    pub fn is_child_control(&self, hwnd: HWND) -> bool {
        self.all_controls().contains(&hwnd)
    }

    pub fn focus_cycle(&self, current: HWND, reverse: bool) {
        let mut order: Vec<HWND> = vec![self.find_edit];
        if self.show_replace {
            order.push(self.replace_edit);
        }
        order.extend([self.btn_next, self.btn_prev]);
        if self.show_replace {
            order.extend([self.btn_replace, self.btn_replace_all]);
        }
        order.extend([
            self.chk_case,
            self.chk_whole_word,
            self.chk_wrap,
            self.chk_regex,
            self.chk_extended,
            self.btn_close,
        ]);
        let idx = order.iter().position(|&h| h == current).unwrap_or(0);
        let next = if reverse {
            if idx == 0 {
                order.len() - 1
            } else {
                idx - 1
            }
        } else {
            (idx + 1) % order.len()
        };
        if let Some(&target) = order.get(next) {
            if !target.is_null() {
                unsafe { SetFocus(target) };
            }
        }
    }
}

/// Refreshes the Win32 live match-count badge (`"3 / 17"`, `"No matches"`, `"3 / 5000+"`)
/// using a cached, capped scan (`MAX_LIVE_MATCH_BADGE`) and repaints only the badge rect on change.
pub(crate) fn refresh_badge(state: &mut crate::win32::app::AppState) {
    if !state.find_bar.visible {
        return;
    }
    let query = state.find_bar.query();
    let opts = state.find_bar.options();
    let mode = state.find_bar.mode();
    let tab_idx = state.active;
    let doc_gen = state.tab().doc_gen;
    let cursor_byte = state.tab().cursor_byte;
    let key = BadgeCache {
        tab_idx,
        doc_gen,
        cursor_byte,
        query: query.clone(),
        case_sensitive: opts.case_sensitive,
        whole_word: opts.whole_word,
        mode,
    };
    if state.find_bar.badge_cache.as_ref() == Some(&key) {
        return;
    }
    let (cur, total, capped) = match_summary_capped(
        &state.tab().text,
        &query,
        cursor_byte,
        opts,
        mode,
        MAX_LIVE_MATCH_BADGE,
    );
    let next_text = format_match_badge(cur, total, capped, !query.is_empty());
    let next_zero = !query.is_empty() && total == 0 && !capped;
    let changed = state.find_bar.badge_text != next_text || state.find_bar.badge_zero != next_zero;
    state.find_bar.badge_text = next_text;
    state.find_bar.badge_zero = next_zero;
    state.find_bar.badge_cache = Some(key);
    if changed {
        let r = state.find_bar.badge_rect;
        if r.right > r.left && r.bottom > r.top {
            unsafe {
                InvalidateRect(state.hwnd, &r, 0);
            }
        }
    }
}

/// Intercepts Find Bar keyboard shortcuts (`Enter`, `Shift+Enter`, `Esc`, `Tab`, `Ctrl+A`,
/// and edit-local `Ctrl+C/V/X/Z/Del`) before main-window accelerators can hijack them.
pub(crate) fn handle_message(state: &mut crate::win32::app::AppState, msg: &MSG) -> bool {
    if !state.find_bar.visible || msg.message != WM_KEYDOWN {
        return false;
    }
    let vk = msg.wParam as u16;
    let in_find = state.find_bar.is_child_control(msg.hwnd);
    if vk == VK_ESCAPE && (in_find || msg.hwnd == state.editor || msg.hwnd == state.hwnd) {
        state.find_bar.close();
        state.layout_children();
        state.invalidate();
        if state.settings.reader_mode != notezero::core::settings::ReaderMode::Reader
            && !state.editor.is_null()
        {
            unsafe { SetFocus(state.editor) };
        }
        return true;
    }
    if !in_find {
        return false;
    }
    let shift = (unsafe { GetKeyState(VK_SHIFT as i32) } as u16 & 0x8000) != 0;
    let ctrl = (unsafe { GetKeyState(VK_CONTROL as i32) } as u16 & 0x8000) != 0;
    let in_edit = msg.hwnd == state.find_bar.find_edit || msg.hwnd == state.find_bar.replace_edit;
    if vk == VK_RETURN {
        if msg.hwnd == state.find_bar.replace_edit {
            state.run_replace_next();
        } else {
            state.run_find(!shift);
        }
        return true;
    }
    if vk == VK_TAB {
        state.find_bar.focus_cycle(msg.hwnd, shift);
        return true;
    }
    if in_edit && ctrl && vk == b'A' as u16 {
        unsafe { SendMessageW(msg.hwnd, EM_SETSEL, 0, -1) };
        return true;
    }
    if in_edit && ((ctrl && matches!(vk as u8, b'C' | b'V' | b'X' | b'Z')) || vk == VK_DELETE) {
        unsafe {
            TranslateMessage(msg);
            DispatchMessageW(msg);
        }
        return true;
    }
    false
}

fn read_hwnd_text(hwnd: HWND) -> String {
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

/// Returns `[pad_x, gap, input_w, badge_w, next_w, prev_w, case_w, word_w, wrap_w, mode_w]`.
fn compute_row1_widths(w: i32, dpi: u32, close_w: i32) -> [i32; 10] {
    let s = |dp: i32| scale_dp(dp, dpi);
    let (px, g, bw, nw, pw, cw, ww, rw, mw, min_in) = if w < s(620) {
        (8, 4, 54, 40, 40, 32, 42, 42, 32, 72)
    } else {
        let bw = if w >= s(680) { 92 } else { 72 };
        (12, 6, bw, 52, 52, 44, 52, 54, 42, 100)
    };
    let (pad_x, gap, badge_w, next_w, prev_w) = (s(px), s(g), s(bw), s(nw), s(pw));
    let (case_w, word_w, wrap_w, mode_w) = (s(cw), s(ww), s(rw), s(mw));
    let fixed = pad_x * 2
        + gap * 9
        + badge_w
        + next_w
        + prev_w
        + case_w
        + word_w
        + wrap_w
        + mode_w * 2
        + close_w;
    let input_w = (w - fixed).clamp(s(min_in), s(260));
    [
        pad_x, gap, input_w, badge_w, next_w, prev_w, case_w, word_w, wrap_w, mode_w,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_99_win32_find_bar_unclipped_at_480dp() {
        for dpi in [96u32, 144u32] {
            let close_w = scale_dp(32, dpi);
            for dp_w in [480, 540, 619, 620, 680, 960] {
                let w = scale_dp(dp_w, dpi);
                let [px, g, iw, bw, nw, pw, cw, ww, rw, mw] = compute_row1_widths(w, dpi, close_w);
                let used = px * 2 + g * 9 + iw + bw + nw + pw + cw + ww + rw + mw * 2 + close_w;
                assert!(used <= w, "clipped at {dp_w}dp @{dpi}dpi: {used} > {w}");
            }
        }
    }
}
