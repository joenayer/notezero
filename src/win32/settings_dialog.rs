//! Native Windows 11 Fluent 2 Settings dialog with live-apply theme, accent, view mode,
//! word wrap, document outline, and editor font size controls persisted to `notezero.ini`.

use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, LoadCursorW, PostQuitMessage, RegisterClassExW, SetCursor,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HTCLIENT, IDC_ARROW, IDC_HAND, MSG, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_SHOW, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WNDCLASSEXW, WS_CAPTION, WS_OVERLAPPED,
    WS_SYSMENU, WS_VISIBLE,
};

use notezero::core::design_tokens::scale_dp;

use crate::win32::app::AppState;
use crate::win32::dialogs::{choose_font_dialog, save_settings};
use crate::win32::fluent_controls::{HitItem, SettingsHit};
use crate::win32::parity_features::{toggle_auto_save, toggle_sync_scroll};
use crate::win32::settings_dialog_paint::paint_settings_dialog;
use crate::win32::theme::{apply_dark_titlebar, UiFonts};
use crate::win32::to_wide;

const MIN_FONT_PT: i32 = 9;
const MAX_FONT_PT: i32 = 24;

static REGISTER_CLASS: Once = Once::new();

pub(crate) struct SettingsDlgState<'a> {
    pub(crate) app: &'a mut AppState,
    pub(crate) hwnd: HWND,
    pub(crate) dpi: u32,
    pub(crate) fonts: UiFonts,
    pub(crate) hover: SettingsHit,
    pub(crate) pressed: SettingsHit,
    pub(crate) hover_tracking: bool,
    pub(crate) hits: Vec<HitItem>,
    pub(crate) closed: bool,
}

impl SettingsDlgState<'_> {
    fn hit_test(&self, x: i32, y: i32) -> SettingsHit {
        for item in &self.hits {
            if x >= item.rect.left
                && x < item.rect.right
                && y >= item.rect.top
                && y < item.rect.bottom
            {
                return item.hit;
            }
        }
        SettingsHit::None
    }

    fn apply_hit(&mut self, hit: SettingsHit) {
        match hit {
            SettingsHit::Theme(mode) => {
                self.app.apply_theme(mode);
                save_settings(&self.app.settings);
                apply_dark_titlebar(self.hwnd, self.app.palette.dark);
            }
            SettingsHit::Accent(mode) => {
                self.app.apply_accent_mode(mode);
                save_settings(&self.app.settings);
            }
            SettingsHit::ViewMode(mode) => {
                self.app.set_reader_mode(mode);
                save_settings(&self.app.settings);
            }
            SettingsHit::WordWrap => {
                self.app.toggle_word_wrap();
                save_settings(&self.app.settings);
            }
            SettingsHit::Outline => {
                self.app.toggle_outline();
                save_settings(&self.app.settings);
            }
            SettingsHit::SyncScroll => {
                toggle_sync_scroll(self.app);
                save_settings(&self.app.settings);
            }
            SettingsHit::AutoSave => {
                toggle_auto_save(self.app);
                save_settings(&self.app.settings);
            }
            SettingsHit::FontDec => {
                let next = (self.app.settings.font_size - 1).clamp(MIN_FONT_PT, MAX_FONT_PT);
                if next != self.app.settings.font_size {
                    self.app.settings.font_size = next;
                    self.app.rebuild_fonts_and_brushes();
                    self.app.invalidate();
                    save_settings(&self.app.settings);
                }
            }
            SettingsHit::FontInc => {
                let next = (self.app.settings.font_size + 1).clamp(MIN_FONT_PT, MAX_FONT_PT);
                if next != self.app.settings.font_size {
                    self.app.settings.font_size = next;
                    self.app.rebuild_fonts_and_brushes();
                    self.app.invalidate();
                    save_settings(&self.app.settings);
                }
            }
            SettingsHit::ChooseFont => {
                if let Some((name, pt)) = choose_font_dialog(
                    self.hwnd,
                    &self.app.settings.font_name,
                    self.app.settings.font_size,
                    self.dpi,
                ) {
                    self.app.settings.font_name = name;
                    self.app.settings.font_size = pt.clamp(8, 72);
                    self.app.rebuild_fonts_and_brushes();
                    self.app.invalidate();
                    save_settings(&self.app.settings);
                }
            }
            SettingsHit::Close => {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
                return;
            }
            SettingsHit::None => return,
        }
        unsafe {
            UpdateWindow(self.app.hwnd);
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }
}

/// Opens the native Fluent 2 Settings modal window owned by the main window.
pub(crate) fn show_settings_dialog(app: &mut AppState) {
    let hinst = app.hinst;
    let owner = app.hwnd;
    let dpi = app.window_dpi();
    let cls = to_wide("NoteZeroSettingsWindow");

    REGISTER_CLASS.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        unsafe {
            RegisterClassExW(&wc);
        }
    });

    let client_w = scale_dp(516, dpi);
    let client_h = scale_dp(548, dpi);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE;
    let mut adj = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut adj, style, 0, 0, dpi);
    }
    let win_w = adj.right - adj.left;
    let win_h = adj.bottom - adj.top;

    let mut owner_r = RECT {
        left: 120,
        top: 80,
        right: 920,
        bottom: 680,
    };
    unsafe {
        let _ = GetWindowRect(owner, &mut owner_r);
    }
    let pos_x = (owner_r.left + ((owner_r.right - owner_r.left) - win_w) / 2).max(20);
    let pos_y = (owner_r.top + ((owner_r.bottom - owner_r.top) - win_h) / 2).max(20);

    let title = to_wide("NoteZero Settings");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            pos_x,
            pos_y,
            win_w,
            win_h,
            owner,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }

    apply_dark_titlebar(hwnd, app.palette.dark);

    app.parity.modal_open = true;
    let mut dlg_state = SettingsDlgState {
        app,
        hwnd,
        dpi,
        fonts: UiFonts::create(dpi),
        hover: SettingsHit::None,
        pressed: SettingsHit::None,
        hover_tracking: false,
        hits: Vec::with_capacity(16),
        closed: false,
    };
    let state_ptr = (&mut dlg_state as *mut SettingsDlgState<'_>) as isize;

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
        EnableWindow(owner, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        loop {
            if dlg_state.closed {
                break;
            }
            let ret = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
            if ret == 0 {
                PostQuitMessage(msg.wParam as i32);
                break;
            }
            if ret < 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
    }
    dlg_state.app.parity.modal_open = false;
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SettingsDlgState<'_>;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let st = unsafe { &mut *ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            if new_dpi >= 72 && new_dpi != st.dpi {
                st.dpi = new_dpi;
                st.fonts = UiFonts::create(new_dpi);
            }
            if lparam != 0 {
                let r = unsafe { *(lparam as *const RECT) };
                unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        r.left,
                        r.top,
                        (r.right - r.left).max(1),
                        (r.bottom - r.top).max(1),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            unsafe {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_PAINT => {
            paint_settings_dialog(st);
            0
        }
        WM_MOUSEMOVE => {
            if !st.hover_tracking {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    TrackMouseEvent(&mut tme);
                }
                st.hover_tracking = true;
            }
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let next = st.hit_test(x, y);
            if next != st.hover {
                st.hover = next;
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            st.hover_tracking = false;
            if st.hover != SettingsHit::None || st.pressed != SettingsHit::None {
                st.hover = SettingsHit::None;
                st.pressed = SettingsHit::None;
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_SETCURSOR => {
            if (lparam & 0xFFFF) as u32 == HTCLIENT && st.hover != SettingsHit::None {
                unsafe {
                    let hand = LoadCursorW(std::ptr::null_mut(), IDC_HAND);
                    SetCursor(hand);
                }
                return 1;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let hit = st.hit_test(x, y);
            if hit != SettingsHit::None {
                st.pressed = hit;
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let prev = st.pressed;
            st.pressed = SettingsHit::None;
            if prev != SettingsHit::None && st.hit_test(x, y) == prev {
                st.apply_hit(prev);
            } else {
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_KEYDOWN => {
            let vk = wparam as u16;
            if vk == VK_ESCAPE || vk == VK_RETURN {
                unsafe {
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            st.closed = true;
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
