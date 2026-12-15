//! Pure Windows 11 Fluent Light Mica & Dark theme palettes plus DWM titlebar/Mica backdrop.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{CreateFontW, DeleteObject, HFONT};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

use crate::win32::to_wide;
use notezero::core::reader::DocSpan;
use notezero::core::settings::ThemeMode;

/// Helper to construct a Win32 `COLORREF` (`0x00BBGGRR`).
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Complete Windows 11 Fluent color palette for editor, tab bar, outline sidebar, status bar,
/// callouts, status pills, and reader view.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: u32,
    pub surface_bg: u32,
    pub tab_strip_bg: u32,
    pub tab_active_bg: u32,
    pub outline_bg: u32,
    pub outline_active_bg: u32,
    pub callout_bg: u32,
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
    pub pill_ok_bg: u32,
    pub pill_ok_fg: u32,
    pub pill_warn_bg: u32,
    pub pill_warn_fg: u32,
    pub pill_err_bg: u32,
    pub pill_err_fg: u32,
    pub pill_info_bg: u32,
    pub pill_info_fg: u32,
}

impl Palette {
    /// Pure Windows 11 Fluent (Light Mica) design tokens.
    pub const fn light() -> Self {
        Self {
            dark: false,
            window_bg: rgb(255, 255, 255),     // #FFFFFF reading canvas
            surface_bg: rgb(243, 245, 249),    // #F3F5F9 Fluent chrome
            tab_strip_bg: rgb(243, 245, 249),  // #F3F5F9 Fluent chrome
            tab_active_bg: rgb(255, 255, 255), // #FFFFFF active tab
            outline_bg: rgb(247, 249, 252),    // #F7F9FC Outline sidebar surface
            outline_active_bg: rgb(230, 241, 251), // #E6F1FB soft Fluent blue active row
            callout_bg: rgb(240, 246, 252),    // #F0F6FC soft blue callout
            text_primary: rgb(27, 31, 36),     // #1B1F24 crisp Fluent ink
            text_muted: rgb(91, 101, 114),     // #5B6572 secondary metadata
            border: rgb(224, 229, 236),        // #E0E5EC hairline divider
            accent: rgb(0, 103, 192),          // #0067C0 Windows Fluent blue
            accent_fg: rgb(255, 255, 255),
            code_bg: rgb(243, 245, 249), // #F3F5F9 subtle code card
            table_stripe_bg: rgb(248, 250, 252), // #F8FAFC crisp table zebra
            find_highlight_bg: rgb(255, 235, 130),
            alert_note: rgb(0, 103, 192),       // #0067C0
            alert_tip: rgb(15, 123, 15),        // #0F7B0F
            alert_important: rgb(130, 80, 223), // #8250DF
            alert_warning: rgb(157, 93, 0),     // #9D5D00
            alert_caution: rgb(196, 43, 28),    // #C42B1C
            diff_add_bg: rgb(223, 246, 221),
            diff_del_bg: rgb(253, 231, 233),
            pill_ok_bg: rgb(223, 246, 221),
            pill_ok_fg: rgb(15, 123, 15),
            pill_warn_bg: rgb(255, 244, 206),
            pill_warn_fg: rgb(157, 93, 0),
            pill_err_bg: rgb(253, 231, 233),
            pill_err_fg: rgb(196, 43, 28),
            pill_info_bg: rgb(230, 241, 251),
            pill_info_fg: rgb(0, 103, 192),
        }
    }

    /// Matching Windows 11 Fluent Dark Mica palette.
    pub const fn dark() -> Self {
        Self {
            dark: true,
            window_bg: rgb(30, 30, 30),
            surface_bg: rgb(32, 34, 38),
            tab_strip_bg: rgb(32, 34, 38),
            tab_active_bg: rgb(42, 45, 51),
            outline_bg: rgb(35, 38, 43),
            outline_active_bg: rgb(29, 52, 74),
            callout_bg: rgb(28, 40, 54),
            text_primary: rgb(235, 237, 240),
            text_muted: rgb(160, 168, 178),
            border: rgb(58, 61, 68),
            accent: rgb(96, 205, 255),
            accent_fg: rgb(18, 18, 18),
            code_bg: rgb(42, 45, 51),
            table_stripe_bg: rgb(36, 39, 44),
            find_highlight_bg: rgb(120, 96, 20),
            alert_note: rgb(96, 205, 255),
            alert_tip: rgb(108, 203, 95),
            alert_important: rgb(179, 136, 255),
            alert_warning: rgb(252, 225, 0),
            alert_caution: rgb(255, 153, 164),
            diff_add_bg: rgb(28, 66, 40),
            diff_del_bg: rgb(82, 32, 32),
            pill_ok_bg: rgb(28, 66, 40),
            pill_ok_fg: rgb(108, 203, 95),
            pill_warn_bg: rgb(74, 58, 20),
            pill_warn_fg: rgb(252, 225, 0),
            pill_err_bg: rgb(82, 32, 36),
            pill_err_fg: rgb(255, 153, 164),
            pill_info_bg: rgb(29, 52, 74),
            pill_info_fg: rgb(96, 205, 255),
        }
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Light | ThemeMode::Paper => Self::light(),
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

    /// Returns `(bg, fg)` Fluent status pill colors when a table cell matches a status label.
    pub fn status_pill_colors(&self, text: &str) -> Option<(u32, u32)> {
        match text.trim().to_ascii_uppercase().as_str() {
            "DONE" | "PASS" | "PASSED" | "OK" | "ACTIVE" | "SHIPPED" | "READY" | "COMPLETE"
            | "COMPLETED" | "GREEN" | "ON TRACK" => Some((self.pill_ok_bg, self.pill_ok_fg)),
            "IN PROGRESS" | "PENDING" | "WARN" | "WARNING" | "WIP" | "REVIEW" | "AT RISK"
            | "AMBER" | "DEGRADED" => Some((self.pill_warn_bg, self.pill_warn_fg)),
            "BLOCKED" | "FAIL" | "FAILED" | "ERROR" | "CRITICAL" | "RED" | "DELAYED" => {
                Some((self.pill_err_bg, self.pill_err_fg))
            }
            "INFO" | "DRAFT" | "PLANNED" | "NEW" | "TODO" | "OPEN" | "BLUE" => {
                Some((self.pill_info_bg, self.pill_info_fg))
            }
            _ => None,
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

/// Applies DWM immersive dark mode, Windows 11 Mica backdrop (`DWMWA_SYSTEMBACKDROP_TYPE`),
/// and rounded corners (`DWMWA_WINDOW_CORNER_PREFERENCE`) via dynamic `dwmapi.dll` lookup.
pub fn apply_dark_titlebar(hwnd: HWND, dark: bool) {
    type DwmSetWindowAttributeFn = unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> i32;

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
    // Attribute 38 = DWMWA_SYSTEMBACKDROP_TYPE -> 2 (DWMSBT_MAINWINDOW = Mica) on Win11 22H2+
    let mica: i32 = 2;
    let _ = unsafe { dwm_set(hwnd, 38, (&mica as *const i32).cast::<c_void>(), size) };
    // Attribute 33 = DWMWA_WINDOW_CORNER_PREFERENCE -> 2 (DWMWCP_ROUND) on Win11
    let round: i32 = 2;
    let _ = unsafe { dwm_set(hwnd, 33, (&round as *const i32).cast::<c_void>(), size) };
}

/// Segoe UI + Consolas ClearType font family scaled by zoom for the Reader View.
pub struct ReaderFonts {
    pub body: HFONT,
    pub bold: HFONT,
    pub italic: HFONT,
    pub bold_italic: HFONT,
    pub strike: HFONT,
    pub code: HFONT,
    pub h1: HFONT,
    pub h2: HFONT,
    pub h3: HFONT,
    pub h4: HFONT,
    pub small: HFONT,
}

impl ReaderFonts {
    pub fn create(zoom_percent: i32, dpi: u32) -> Self {
        let dpi_scale = (dpi.clamp(72, 384) as f32) / 96.0;
        let scale = ((zoom_percent.clamp(25, 500) as f32) / 100.0) * dpi_scale;
        let px = |base: f32| -> i32 { -((base * scale).round() as i32).max(9) };
        let ui = to_wide("Segoe UI");
        let mono = to_wide("Consolas");
        let mk = |face: &[u16], h: i32, weight: i32, italic: u32, strike: u32| unsafe {
            CreateFontW(
                h,
                0,
                0,
                0,
                weight,
                italic,
                0,
                strike,
                0,
                0,
                0,
                5,
                0,
                face.as_ptr(),
            )
        };
        Self {
            body: mk(&ui, px(15.0), 400, 0, 0),
            bold: mk(&ui, px(15.0), 700, 0, 0),
            italic: mk(&ui, px(15.0), 400, 1, 0),
            bold_italic: mk(&ui, px(15.0), 700, 1, 0),
            strike: mk(&ui, px(15.0), 400, 0, 1),
            code: mk(&mono, px(13.5), 400, 0, 0),
            h1: mk(&ui, px(28.0), 700, 0, 0),
            h2: mk(&ui, px(22.0), 700, 0, 0),
            h3: mk(&ui, px(18.0), 600, 0, 0),
            h4: mk(&ui, px(16.0), 600, 0, 0),
            small: mk(&ui, px(12.5), 600, 0, 0),
        }
    }

    pub fn for_span(&self, span: &DocSpan) -> HFONT {
        if span.style.code {
            self.code
        } else if span.style.strike {
            self.strike
        } else if span.style.bold && span.style.italic {
            self.bold_italic
        } else if span.style.bold {
            self.bold
        } else if span.style.italic {
            self.italic
        } else {
            self.body
        }
    }

    pub fn for_heading(&self, level: u8) -> HFONT {
        match level {
            1 => self.h1,
            2 => self.h2,
            3 => self.h3,
            _ => self.h4,
        }
    }
}

impl Drop for ReaderFonts {
    fn drop(&mut self) {
        unsafe {
            for f in [
                self.body,
                self.bold,
                self.italic,
                self.bold_italic,
                self.strike,
                self.code,
                self.h1,
                self.h2,
                self.h3,
                self.h4,
                self.small,
            ] {
                if !f.is_null() {
                    DeleteObject(f);
                }
            }
        }
    }
}
