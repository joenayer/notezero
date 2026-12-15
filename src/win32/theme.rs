//! Windows 11 Light/Dark/System theme palette and DWM dark titlebar integration.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
};

use ferritepad::core::settings::ThemeMode;
use crate::win32::to_wide;

/// Helper to construct a Win32 `COLORREF` (`0x00BBGGRR`).
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Complete Windows 11 Fluent color palette for editor, tab bar, status bar, and reader view.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: u32,
    pub surface_bg: u32,
    pub tab_strip_bg: u32,
    pub tab_active_bg: u32,
    pub text_primary: u32,
    pub text_muted: u32,
    pub border: u32,
    pub accent: u32,
    pub accent_fg: u32,
    pub code_bg: u32,
    pub table_stripe_bg: u32,
    pub find_highlight_bg: u32,
    pub alert_note: u32,
    pub alert_tip: u32,
    pub alert_important: u32,
    pub alert_warning: u32,
    pub alert_caution: u32,
    pub diff_add_bg: u32,
    pub diff_del_bg: u32,
}

impl Palette {
    pub const fn light() -> Self {
        Self {
            dark: false,
            window_bg: rgb(255, 255, 255),
            surface_bg: rgb(246, 248, 250),
            tab_strip_bg: rgb(243, 243, 243),
            tab_active_bg: rgb(255, 255, 255),
            text_primary: rgb(31, 35, 40),
            text_muted: rgb(89, 99, 110),
            border: rgb(208, 215, 222),
            accent: rgb(0, 103, 192),
            accent_fg: rgb(255, 255, 255),
            code_bg: rgb(239, 241, 243),
            table_stripe_bg: rgb(246, 248, 250),
            find_highlight_bg: rgb(255, 235, 130),
            alert_note: rgb(9, 105, 218),
            alert_tip: rgb(26, 127, 55),
            alert_important: rgb(130, 80, 223),
            alert_warning: rgb(154, 103, 0),
            alert_caution: rgb(207, 34, 46),
            diff_add_bg: rgb(218, 251, 225),
            diff_del_bg: rgb(255, 235, 233),
        }
    }

    pub const fn dark() -> Self {
        Self {
            dark: true,
            window_bg: rgb(30, 30, 30),
            surface_bg: rgb(37, 37, 38),
            tab_strip_bg: rgb(32, 32, 32),
            tab_active_bg: rgb(45, 45, 48),
            text_primary: rgb(232, 232, 232),
            text_muted: rgb(160, 160, 160),
            border: rgb(62, 62, 66),
            accent: rgb(96, 205, 255),
            accent_fg: rgb(18, 18, 18),
            code_bg: rgb(45, 45, 48),
            table_stripe_bg: rgb(36, 36, 39),
            find_highlight_bg: rgb(120, 96, 20),
            alert_note: rgb(88, 166, 255),
            alert_tip: rgb(63, 185, 80),
            alert_important: rgb(163, 113, 247),
            alert_warning: rgb(210, 153, 34),
            alert_caution: rgb(248, 81, 73),
            diff_add_bg: rgb(28, 66, 40),
            diff_del_bg: rgb(82, 32, 32),
        }
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::System => {
                if is_system_dark_mode() {
                    Self::dark()
                } else {
                    Self::light()
                }
            }
        }
    }
}

/// Reads Windows 10/11 `AppsUseLightTheme` registry DWORD to determine system dark mode.
pub fn is_system_dark_mode() -> bool {
    let subkey = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value_name = to_wide("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut data_size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast::<c_void>(),
            &mut data_size,
        )
    };
    status == 0 && data == 0
}

/// Applies DWM immersive dark mode to the window titlebar via dynamic `dwmapi.dll` lookup.
pub fn apply_dark_titlebar(hwnd: HWND, dark: bool) {
    type DwmSetWindowAttributeFn =
        unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> i32;

    let dll = to_wide("dwmapi.dll");
    let hmod = unsafe { LoadLibraryW(dll.as_ptr()) };
    if hmod.is_null() {
        return;
    }
    let proc = unsafe { GetProcAddress(hmod, c"DwmSetWindowAttribute".as_ptr().cast::<u8>()) };
    let Some(func_ptr) = proc else {
        return;
    };
    let dwm_set: DwmSetWindowAttributeFn = unsafe { std::mem::transmute(func_ptr) };
    let val: i32 = i32::from(dark);
    let size = std::mem::size_of::<i32>() as u32;
    // Attribute 20 = DWMWA_USE_IMMERSIVE_DARK_MODE (Win11 & Win10 20H1+), fallback 19
    let hr = unsafe { dwm_set(hwnd, 20, (&val as *const i32).cast::<c_void>(), size) };
    if hr != 0 {
        let _ = unsafe { dwm_set(hwnd, 19, (&val as *const i32).cast::<c_void>(), size) };
    }
}
