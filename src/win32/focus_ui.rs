//! Typora-parity Focus Mode (`F8`) and Typewriter Mode (`F9`) Win32 controller.
//!
//! - **Typewriter Mode (`F9`)**: Keeps the active cursor line vertically centered in the
//!   `EDIT` viewport via reentrancy-guarded `EM_LINESCROLL` on caret moves (never fighting
//!   mouse-wheel scrolling).
//! - **Focus Mode (`F8`)**: Frames the active Markdown/prose paragraph in `EDIT` using two
//!   click-through `WS_EX_LAYERED | WS_EX_TRANSPARENT` child dim bands (`alpha = 148`) above
//!   and below the active paragraph, and dims non-active blocks in `ReaderView`.

use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, GetDC, GetTextMetricsW, ReleaseDC, SelectObject, PAINTSTRUCT,
    TEXTMETRICW,
};
use windows_sys::Win32::UI::Controls::{
    EM_GETFIRSTVISIBLELINE, EM_GETRECT, EM_GETSEL, EM_LINEFROMCHAR, EM_LINEINDEX, EM_LINESCROLL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetSystemMetrics,
    GetWindowLongPtrW, RegisterClassExW, SendMessageW, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HWND_TOP,
    LWA_ALPHA, SM_CXVSCROLL, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNA, WM_ERASEBKGND, WM_PAINT,
    WNDCLASSEXW, WS_CHILD, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use notezero::core::focus_mode::{active_paragraph_range, typewriter_scroll_delta};
use notezero::core::settings::ReaderMode;

use crate::win32::app::AppState;
use crate::win32::to_wide;

const FOCUS_BAND_ALPHA: u8 = 148;
static REGISTER_BAND_CLASS: Once = Once::new();

/// Runtime handles for Typora Focus Mode (`F8`) & Typewriter Mode (`F9`).
pub(crate) struct FocusModeState {
    pub(crate) focus_enabled: bool,
    pub(crate) typewriter_enabled: bool,
    pub(crate) top_band: HWND,
    pub(crate) bottom_band: HWND,
    pub(crate) centering_guard: bool,
}

impl Default for FocusModeState {
    fn default() -> Self {
        Self {
            focus_enabled: false,
            typewriter_enabled: false,
            top_band: std::ptr::null_mut(),
            bottom_band: std::ptr::null_mut(),
            centering_guard: false,
        }
    }
}

impl FocusModeState {
    pub(crate) fn destroy_bands(&mut self) {
        unsafe {
            if !self.top_band.is_null() {
                DestroyWindow(self.top_band);
                self.top_band = std::ptr::null_mut();
            }
            if !self.bottom_band.is_null() {
                DestroyWindow(self.bottom_band);
                self.bottom_band = std::ptr::null_mut();
            }
        }
    }

    pub(crate) fn hide_bands(&self) {
        unsafe {
            if !self.top_band.is_null() {
                ShowWindow(self.top_band, SW_HIDE);
            }
            if !self.bottom_band.is_null() {
                ShowWindow(self.bottom_band, SW_HIDE);
            }
        }
    }
}

fn ensure_bands_created(app: &mut AppState) {
    if !app.focus.top_band.is_null() && !app.focus.bottom_band.is_null() {
        return;
    }
    let hinst = app.hinst;
    let cls = to_wide("NoteZeroFocusDimBand");
    REGISTER_BAND_CLASS.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(band_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        unsafe {
            RegisterClassExW(&wc);
        }
    });
    let empty = to_wide("");
    let make = || unsafe {
        let h = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT,
            cls.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            app.hwnd,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if !h.is_null() {
            SetLayeredWindowAttributes(h, 0, FOCUS_BAND_ALPHA, LWA_ALPHA);
            SetWindowLongPtrW(h, GWLP_USERDATA, app.editor_brush as isize);
        }
        h
    };
    app.focus.top_band = make();
    app.focus.bottom_band = make();
}

pub(crate) fn refresh_band_brushes(app: &AppState) {
    unsafe {
        if !app.focus.top_band.is_null() {
            SetWindowLongPtrW(app.focus.top_band, GWLP_USERDATA, app.editor_brush as isize);
        }
        if !app.focus.bottom_band.is_null() {
            SetWindowLongPtrW(
                app.focus.bottom_band,
                GWLP_USERDATA,
                app.editor_brush as isize,
            );
        }
    }
}

pub(crate) fn toggle_focus_mode(app: &mut AppState) {
    app.focus.focus_enabled = !app.focus.focus_enabled;
    app.set_notice(
        if app.focus.focus_enabled {
            "Focus Mode ON (F8)"
        } else {
            "Focus Mode OFF"
        }
        .into(),
        false,
    );
    app.refresh_menus();
    update_focus_overlays(app);
    app.invalidate();
}

pub(crate) fn toggle_typewriter_mode(app: &mut AppState) {
    app.focus.typewriter_enabled = !app.focus.typewriter_enabled;
    app.set_notice(
        if app.focus.typewriter_enabled {
            "Typewriter Mode ON (F9)"
        } else {
            "Typewriter Mode OFF"
        }
        .into(),
        false,
    );
    app.refresh_menus();
    if app.focus.typewriter_enabled {
        center_editor_typewriter(app);
    }
    update_focus_overlays(app);
    app.invalidate();
}

fn editor_line_height(app: &AppState) -> i32 {
    unsafe {
        let hdc = GetDC(app.editor);
        if hdc.is_null() {
            return 18;
        }
        let old = SelectObject(hdc, app.editor_font);
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(hdc, &mut tm);
        SelectObject(hdc, old);
        ReleaseDC(app.editor, hdc);
        (tm.tmHeight + tm.tmExternalLeading).max(12)
    }
}

/// Centers the active caret line at ~50% viewport height when Typewriter Mode (`F9`) is ON.
pub(crate) fn center_editor_typewriter(app: &mut AppState) {
    if !app.focus.typewriter_enabled
        || app.focus.centering_guard
        || app.editor.is_null()
        || app.settings.reader_mode == ReaderMode::Reader
    {
        return;
    }
    app.focus.centering_guard = true;
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        SendMessageW(app.editor, EM_GETRECT, 0, (&mut rc as *mut RECT) as LPARAM);
        let lh = editor_line_height(app);
        let vis_lines = ((rc.bottom - rc.top) / lh).max(1) as usize;
        let mut sel_start: u32 = 0;
        let mut sel_end: u32 = 0;
        SendMessageW(
            app.editor,
            EM_GETSEL,
            (&mut sel_start as *mut u32) as WPARAM,
            (&mut sel_end as *mut u32) as LPARAM,
        );
        let caret_line =
            SendMessageW(app.editor, EM_LINEFROMCHAR, sel_start as usize, 0).max(0) as usize;
        let first_vis = SendMessageW(app.editor, EM_GETFIRSTVISIBLELINE, 0, 0).max(0) as usize;
        let delta = typewriter_scroll_delta(caret_line, first_vis, vis_lines);
        if delta != 0 {
            SendMessageW(app.editor, EM_LINESCROLL, 0, delta);
        }
    }
    app.focus.centering_guard = false;
}

/// Positions or hides the two click-through Focus Mode dim bands over the Win32 `EDIT` control.
pub(crate) fn update_focus_overlays(app: &mut AppState) {
    if !app.focus.focus_enabled
        || app.editor.is_null()
        || app.settings.reader_mode == ReaderMode::Reader
    {
        app.focus.hide_bands();
        return;
    }
    ensure_bands_created(app);
    refresh_band_brushes(app);

    let area = app.editor_pane_rect();
    let vscroll_w = unsafe { GetSystemMetrics(SM_CXVSCROLL) }.max(16);
    let band_w = (area.right - area.left - vscroll_w).max(0);
    let total_h = (area.bottom - area.top).max(0);
    if band_w <= 0 || total_h <= 0 {
        app.focus.hide_bands();
        return;
    }

    let cur0 = app.tab().cursor_line.saturating_sub(1);
    let range = active_paragraph_range(&app.tab().text, cur0);
    let lh = editor_line_height(app);

    let (top_y, bot_y) = unsafe {
        let start_idx = SendMessageW(app.editor, EM_LINEINDEX, range.start_line, 0);
        let end_idx = SendMessageW(app.editor, EM_LINEINDEX, range.end_line, 0);
        if start_idx < 0 || end_idx < 0 {
            (0, total_h)
        } else {
            let y1 = crate::win32::source_highlight::editor_pos_from_char_y(
                app.editor,
                start_idx as usize,
                app.is_richedit,
            )
            .unwrap_or(0)
            .clamp(0, total_h);
            let y2 = (crate::win32::source_highlight::editor_pos_from_char_y(
                app.editor,
                end_idx as usize,
                app.is_richedit,
            )
            .unwrap_or(y1)
                + lh
                + 2)
            .clamp(y1, total_h);
            (y1, y2)
        }
    };

    unsafe {
        if top_y > 0 {
            SetWindowPos(
                app.focus.top_band,
                HWND_TOP,
                area.left,
                area.top,
                band_w,
                top_y,
                SWP_NOACTIVATE,
            );
            ShowWindow(app.focus.top_band, SW_SHOWNA);
        } else {
            ShowWindow(app.focus.top_band, SW_HIDE);
        }
        let bot_h = (total_h - bot_y).max(0);
        if bot_h > 0 {
            SetWindowPos(
                app.focus.bottom_band,
                HWND_TOP,
                area.left,
                area.top + bot_y,
                band_w,
                bot_h,
                SWP_NOACTIVATE,
            );
            ShowWindow(app.focus.bottom_band, SW_SHOWNA);
        } else {
            ShowWindow(app.focus.bottom_band, SW_HIDE);
        }
    }
}

unsafe extern "system" fn band_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut cr);
            let brush =
                GetWindowLongPtrW(hwnd, GWLP_USERDATA) as windows_sys::Win32::Graphics::Gdi::HBRUSH;
            if !brush.is_null() {
                FillRect(hdc, &cr, brush);
            }
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
