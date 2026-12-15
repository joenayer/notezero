//! Inline Find & Replace bar with accessible UIA button labels, Match Case,
//! Wrap Around, live match counter, and RustyPad Copper-Rust surface styling.

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, FillRect, HDC, HFONT, LineTo, MoveToEx, PS_SOLID,
    SelectObject,
};
use windows_sys::Win32::UI::Controls::BST_CHECKED;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_PUSHBUTTON, CreateWindowExW, ES_AUTOHSCROLL,
    GetWindowTextLengthW, GetWindowTextW, HMENU, MoveWindow, SW_HIDE, SW_SHOW, SendMessageW,
    SetWindowTextW, ShowWindow, WM_SETFONT, WS_BORDER, WS_CHILD, WS_TABSTOP,
};

use rustypad::core::search::SearchOptions;
use crate::win32::theme::Palette;
use crate::win32::{
    IDC_FIND_CLOSE, IDC_FIND_COUNT, IDC_FIND_INPUT, IDC_FIND_NEXT, IDC_FIND_PREV, IDC_MATCH_CASE,
    IDC_REPLACE_ALL, IDC_REPLACE_INPUT, IDC_REPLACE_NEXT, IDC_WRAP_AROUND, from_wide, to_wide,
};

const EM_SETCUEBANNER: u32 = 0x1501;
const SS_CENTERIMAGE: u32 = 0x0200;

pub const FIND_BAR_HEIGHT_SINGLE: i32 = 40;
pub const FIND_BAR_HEIGHT_REPLACE: i32 = 76;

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
    pub chk_wrap: HWND,
    pub btn_close: HWND,
    pub lbl_count: HWND,
}

impl FindBar {
    pub fn create(parent: HWND, hinst: HINSTANCE, ui_font: HFONT) -> Self {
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
            if !h.is_null() && !ui_font.is_null() {
                unsafe {
                    SendMessageW(h, WM_SETFONT, ui_font as WPARAM, 1 as LPARAM);
                }
            }
            h
        };

        let find_edit = make(
            &edit_cls,
            "",
            WS_CHILD | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            IDC_FIND_INPUT,
        );
        let replace_edit = make(
            &edit_cls,
            "",
            WS_CHILD | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            IDC_REPLACE_INPUT,
        );
        let btn_next = make(
            &btn_cls,
            "Find Next",
            WS_CHILD | WS_TABSTOP | BS_PUSHBUTTON as u32,
            IDC_FIND_NEXT,
        );
        let btn_prev = make(
            &btn_cls,
            "Find Previous",
            WS_CHILD | WS_TABSTOP | BS_PUSHBUTTON as u32,
            IDC_FIND_PREV,
        );
        let btn_replace = make(
            &btn_cls,
            "Replace Next",
            WS_CHILD | WS_TABSTOP | BS_PUSHBUTTON as u32,
            IDC_REPLACE_NEXT,
        );
        let btn_replace_all = make(
            &btn_cls,
            "Replace All",
            WS_CHILD | WS_TABSTOP | BS_PUSHBUTTON as u32,
            IDC_REPLACE_ALL,
        );
        let chk_case = make(
            &btn_cls,
            "Match Case",
            WS_CHILD | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            IDC_MATCH_CASE,
        );
        let chk_wrap = make(
            &btn_cls,
            "Wrap Around",
            WS_CHILD | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            IDC_WRAP_AROUND,
        );
        let btn_close = make(
            &btn_cls,
            "Close Find Bar",
            WS_CHILD | WS_TABSTOP | BS_PUSHBUTTON as u32,
            IDC_FIND_CLOSE,
        );
        let lbl_count = make(&static_cls, "", WS_CHILD | SS_CENTERIMAGE, IDC_FIND_COUNT);

        // Cue banners & default Wrap Around = checked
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
            chk_wrap,
            btn_close,
            lbl_count,
        }
    }

    pub fn height(&self) -> i32 {
        if !self.visible {
            0
        } else if self.show_replace {
            FIND_BAR_HEIGHT_REPLACE
        } else {
            FIND_BAR_HEIGHT_SINGLE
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
                self.chk_wrap,
                self.lbl_count,
                self.btn_close,
            ] {
                ShowWindow(h, row1);
            }
            for h in [self.replace_edit, self.btn_replace, self.btn_replace_all] {
                ShowWindow(h, row2);
            }
        }
    }

    pub fn layout(&self, area: RECT) {
        if !self.visible {
            return;
        }
        let w = (area.right - area.left).max(320);
        let y1 = area.top + 6;
        let h = 26;
        let input_w = (w - 494).clamp(140, 300);

        let mut x = area.left + 12;
        unsafe {
            MoveWindow(self.find_edit, x, y1, input_w, h, 1);
            x += input_w + 6;
            MoveWindow(self.btn_next, x, y1, 76, h, 1);
            x += 80;
            MoveWindow(self.btn_prev, x, y1, 92, h, 1);
            x += 96;
            MoveWindow(self.chk_case, x, y1, 92, h, 1);
            x += 96;
            MoveWindow(self.chk_wrap, x, y1, 98, h, 1);
            x += 102;
            let count_w = (area.right - x - 104).max(60);
            MoveWindow(self.lbl_count, x, y1, count_w, h, 1);
            MoveWindow(self.btn_close, area.right - 98, y1, 90, h, 1);

            if self.show_replace {
                let y2 = area.top + 42;
                let mut rx = area.left + 12;
                MoveWindow(self.replace_edit, rx, y2, input_w, h, 1);
                rx += input_w + 6;
                MoveWindow(self.btn_replace, rx, y2, 92, h, 1);
                rx += 96;
                MoveWindow(self.btn_replace_all, rx, y2, 86, h, 1);
            }
        }
    }

    /// Paints the Find & Replace bar surface, Warm Copper-Rust left accent bar, and bottom hairline.
    pub fn paint_background(&self, hdc: HDC, rect: RECT, palette: &Palette) {
        unsafe {
            let bg = CreateSolidBrush(palette.surface_bg);
            FillRect(hdc, &rect, bg);
            DeleteObject(bg);

            let accent_strip = RECT {
                left: rect.left,
                top: rect.top,
                right: rect.left + 3,
                bottom: rect.bottom - 1,
            };
            let ab = CreateSolidBrush(palette.accent_pill_bg);
            FillRect(hdc, &accent_strip, ab);
            DeleteObject(ab);

            let pen = CreatePen(PS_SOLID, 1, palette.border);
            let old_p = SelectObject(hdc, pen);
            MoveToEx(hdc, rect.left, rect.bottom - 1, std::ptr::null_mut());
            LineTo(hdc, rect.right, rect.bottom - 1);
            SelectObject(hdc, old_p);
            DeleteObject(pen);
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
        let wrap_around =
            unsafe { SendMessageW(self.chk_wrap, BM_GETCHECK, 0, 0) } as u32 == BST_CHECKED;
        SearchOptions {
            case_sensitive,
            wrap_around,
            whole_word: false,
        }
    }

    pub fn set_match_count(&self, current: usize, total: usize, has_query: bool) {
        let text = if !has_query {
            String::new()
        } else if total == 0 {
            "No results".to_owned()
        } else {
            format!("{current} of {total}")
        };
        let w = to_wide(&text);
        unsafe {
            SetWindowTextW(self.lbl_count, w.as_ptr());
        }
    }

    pub fn is_child_control(&self, hwnd: HWND) -> bool {
        [
            self.find_edit,
            self.replace_edit,
            self.btn_next,
            self.btn_prev,
            self.btn_replace,
            self.btn_replace_all,
            self.chk_case,
            self.chk_wrap,
            self.btn_close,
            self.lbl_count,
        ]
        .contains(&hwnd)
    }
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
