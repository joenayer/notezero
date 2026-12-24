//! Native Windows 11 Fluent 2 Settings dialog with live-apply theme, accent, view mode,
//! word wrap, document outline, and editor font size controls persisted to `notezero.ini`.

use std::sync::atomic::AtomicBool;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetWindowLongPtrW, LoadCursorW, SetCursor, SetWindowLongPtrW,
    SetWindowPos, GWLP_USERDATA, HTCLIENT, IDC_HAND, SWP_NOACTIVATE, SWP_NOZORDER, WM_CLOSE,
    WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

use notezero::core::design_tokens::scale_dp;

use crate::win32::app::AppState;
use crate::win32::dialogs::{choose_font_dialog, save_settings};
use crate::win32::fluent_controls::{HitItem, SettingsHit};
use crate::win32::modal_util::{
    create_centered_modal, register_window_class, run_modal_loop, ModalLoopOpts, ModalSpec,
    ModalYPos,
};
use crate::win32::parity_features::{toggle_auto_save, toggle_sync_scroll};
use crate::win32::settings_dialog_paint::paint_settings_dialog;
use crate::win32::theme::{apply_dark_titlebar, UiFonts};

const MIN_FONT_PT: i32 = 9;
const MAX_FONT_PT: i32 = 24;

static REGISTER_CLASS: AtomicBool = AtomicBool::new(false);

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
                apply_dark_titlebar(self.hwnd, self.app.palette.dark);
            }
            SettingsHit::Accent(mode) => self.app.apply_accent_mode(mode),
            SettingsHit::ViewMode(mode) => self.app.set_reader_mode(mode),
            SettingsHit::WordWrap => self.app.toggle_word_wrap(),
            SettingsHit::Outline => self.app.toggle_outline(),
            SettingsHit::SyncScroll => toggle_sync_scroll(self.app),
            SettingsHit::AutoSave => toggle_auto_save(self.app),
            SettingsHit::FontDec | SettingsHit::FontInc => {
                let delta = if matches!(hit, SettingsHit::FontInc) {
                    1
                } else {
                    -1
                };
                let next = (self.app.settings.font_size + delta).clamp(MIN_FONT_PT, MAX_FONT_PT);
                if next == self.app.settings.font_size {
                    return;
                }
                self.app.settings.font_size = next;
                self.app.rebuild_fonts_and_brushes();
                self.app.invalidate();
            }
            SettingsHit::ChooseFont => {
                let Some((name, pt)) = choose_font_dialog(
                    self.hwnd,
                    &self.app.settings.font_name,
                    self.app.settings.font_size,
                    self.dpi,
                ) else {
                    return;
                };
                self.app.settings.font_name = name;
                self.app.settings.font_size = pt.clamp(8, 72);
                self.app.rebuild_fonts_and_brushes();
                self.app.invalidate();
            }
            SettingsHit::Close => {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
                return;
            }
            SettingsHit::None => return,
        }
        save_settings(&self.app.settings);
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
    let cls = register_window_class(
        &REGISTER_CLASS,
        hinst,
        "NoteZeroSettingsWindow",
        Some(settings_wnd_proc),
        true,
    );

    let client_w = scale_dp(516, dpi);
    let client_h = scale_dp(548, dpi);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE;
    let hwnd = create_centered_modal(&ModalSpec {
        hinst,
        owner,
        dpi,
        cls: &cls,
        title: "NoteZero Settings",
        style,
        client_size: [client_w, client_h],
        y_pos: ModalYPos::Center,
        dark: app.palette.dark,
    });
    if hwnd.is_null() {
        return;
    }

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
    let dlg_ptr: *mut SettingsDlgState<'_> = &mut dlg_state;
    unsafe {
        run_modal_loop(
            &ModalLoopOpts {
                hwnd,
                owner,
                state_ptr: dlg_ptr as isize,
                closed_ptr: std::ptr::addr_of!((*dlg_ptr).closed),
                focus_hwnd: std::ptr::null_mut(),
                select_all: false,
                use_dialog_msg: false,
                esc_closes: false,
            },
            None,
        );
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
