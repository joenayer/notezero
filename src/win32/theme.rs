//! RustyPad Oxidized Copper + Obsidian/Alabaster Light/Dark/System theme palette,
//! Windows 11 variable font resolution, and DWM dark titlebar integration.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC, TEXTMETRICW,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
};

use rustypad::core::settings::ThemeMode;
use crate::win32::to_wide;

/// Helper to construct a Win32 `COLORREF` (`0x00BBGGRR`).
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

/// Complete RustyPad semantic color palette for editor, tab bar, find bar, status bar, and reader view.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub window_bg: u32,
    pub surface_bg: u32,
    pub card_bg: u32,
    pub tab_strip_bg: u32,
    pub tab_active_bg: u32,
    pub text_primary: u32,
    pub text_muted: u32,
    pub border: u32,
    pub accent: u32,
    pub accent_pill_bg: u32,
    pub accent_fg: u32,
    pub code_bg: u32,
    pub table_stripe_bg: u32,
    pub find_highlight_bg: u32,
    pub alert_note: u32,
    pub alert_note_tint: u32,
    pub alert_tip: u32,
    pub alert_tip_tint: u32,
    pub alert_important: u32,
    pub alert_warning: u32,
    pub alert_warning_tint: u32,
    pub alert_caution: u32,
    pub alert_caution_tint: u32,
    pub diff_add_bg: u32,
    pub diff_del_bg: u32,
}

impl Palette {
    /// Light Mode — Warm Alabaster (`#FAF8F5`) + Warm Stone (`#F0ECE6`) + Warm Copper-Rust (`#C45A1B`).
    pub const fn light() -> Self {
        Self {
            dark: false,
            window_bg: rgb(250, 248, 245),       // #FAF8F5 Warm Alabaster
            surface_bg: rgb(240, 236, 230),      // #F0ECE6 Warm Stone
            card_bg: rgb(245, 242, 236),         // #F5F2EC Card / Callout Surface
            tab_strip_bg: rgb(240, 236, 230),    // #F0ECE6 Warm Stone
            tab_active_bg: rgb(250, 248, 245),   // #FAF8F5 blends into canvas
            text_primary: rgb(30, 31, 34),       // #1E1F22 Obsidian Ink
            text_muted: rgb(92, 98, 110),        // #5C626E Secondary Text
            border: rgb(221, 214, 204),          // #DDD6CC Subtle Border
            accent: rgb(196, 90, 27),            // #C45A1B Warm Copper-Rust
            accent_pill_bg: rgb(217, 107, 39),   // #D96B27 Active Pill Fill
            accent_fg: rgb(255, 255, 255),       // #FFFFFF Pure White
            code_bg: rgb(245, 242, 236),         // #F5F2EC Code Card
            table_stripe_bg: rgb(245, 242, 236), // #F5F2EC Table Stripe
            find_highlight_bg: rgb(251, 227, 166),
            alert_note: rgb(196, 90, 27),        // #C45A1B Copper-Rust
            alert_note_tint: rgb(253, 241, 232), // #FDF1E8
            alert_tip: rgb(53, 115, 80),         // #357350 Crisp Sage Green
            alert_tip_tint: rgb(233, 244, 238),  // #E9F4EE
            alert_important: rgb(217, 107, 39),  // #D96B27 Bright Copper
            alert_warning: rgb(184, 125, 20),    // #B87D14 Amber Gold
            alert_warning_tint: rgb(251, 243, 224),
            alert_caution: rgb(192, 53, 53),     // #C03535 Oxidized Crimson
            alert_caution_tint: rgb(251, 236, 236),
            diff_add_bg: rgb(233, 244, 238),     // #E9F4EE
            diff_del_bg: rgb(251, 236, 236),     // #FBECEC
        }
    }

    /// Dark Mode — Obsidian Slate (`#1E1F22`) + Mica Charcoal (`#272A30`) + Warm Copper-Rust (`#D96B27`).
    pub const fn dark() -> Self {
        Self {
            dark: true,
            window_bg: rgb(30, 31, 34),          // #1E1F22 Obsidian Slate
            surface_bg: rgb(39, 42, 48),         // #272A30 Mica Charcoal
            card_bg: rgb(35, 38, 44),            // #23262C Card / Callout Surface
            tab_strip_bg: rgb(39, 42, 48),       // #272A30 Mica Charcoal
            tab_active_bg: rgb(30, 31, 34),      // #1E1F22 blends into canvas
            text_primary: rgb(242, 244, 248),    // #F2F4F8 Crisp Alabaster
            text_muted: rgb(166, 174, 188),      // #A6AEBC Secondary Text
            border: rgb(52, 56, 64),             // #343840 Subtle Border
            accent: rgb(217, 107, 39),           // #D96B27 Warm Copper-Rust
            accent_pill_bg: rgb(217, 107, 39),   // #D96B27 Active Pill Fill
            accent_fg: rgb(255, 255, 255),       // #FFFFFF Pure White
            code_bg: rgb(35, 38, 44),            // #23262C Code Card
            table_stripe_bg: rgb(35, 38, 44),    // #23262C Table Stripe
            find_highlight_bg: rgb(74, 55, 24),
            alert_note: rgb(217, 107, 39),       // #D96B27 Copper-Rust
            alert_note_tint: rgb(51, 36, 28),    // #33241C
            alert_tip: rgb(77, 139, 104),        // #4D8B68 Crisp Sage Green
            alert_tip_tint: rgb(29, 45, 36),     // #1D2D24
            alert_important: rgb(229, 122, 53),  // #E57A35 Copper Hover
            alert_warning: rgb(229, 169, 60),    // #E5A93C Amber Gold
            alert_warning_tint: rgb(51, 43, 29), // #332B1D
            alert_caution: rgb(217, 75, 75),     // #D94B4B Oxidized Crimson
            alert_caution_tint: rgb(51, 30, 30), // #331E1E
            diff_add_bg: rgb(29, 45, 36),        // #1D2D24
            diff_del_bg: rgb(51, 30, 30),        // #331E1E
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

    /// Returns `(pill_background, pill_foreground)` colors for semantic format badge pills.
    pub const fn badge_colors(&self, badge: &str) -> (u32, u32) {
        let b = badge.as_bytes();
        match b {
            b"MD" => (rgb(217, 107, 39), rgb(255, 255, 255)),       // Warm Copper-Rust
            b"CSV" | b"TSV" => (rgb(77, 139, 104), rgb(255, 255, 255)), // Crisp Sage Green
            b"JSON" | b"YAML" | b"TOML" => (rgb(229, 169, 60), rgb(30, 31, 34)), // Amber Gold
            b"LOG" => (rgb(217, 138, 43), rgb(30, 31, 34)),         // Slate Amber
            b"DIFF" => (rgb(77, 139, 104), rgb(255, 255, 255)),     // Copper-Teal
            _ => (self.card_bg, self.text_muted),
        }
    }
}

unsafe extern "system" fn font_enum_cb(
    _lf: *const LOGFONTW,
    _tm: *const TEXTMETRICW,
    _font_type: u32,
    lparam: LPARAM,
) -> i32 {
    if lparam != 0 {
        let found = unsafe { &mut *(lparam as *mut bool) };
        *found = true;
    }
    0
}

/// Checks whether a GDI font family is installed on the host Windows machine.
pub fn has_font_family(name: &str) -> bool {
    let mut lf: LOGFONTW = unsafe { std::mem::zeroed() };
    lf.lfCharSet = DEFAULT_CHARSET;
    for (dst, src) in lf.lfFaceName.iter_mut().zip(name.encode_utf16()) {
        *dst = src;
    }
    let mut found = false;
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if !dc.is_null() {
            EnumFontFamiliesExW(
                dc,
                &lf,
                Some(font_enum_cb),
                (&mut found as *mut bool) as LPARAM,
                0,
            );
            ReleaseDC(std::ptr::null_mut(), dc);
        }
    }
    found
}

/// Resolves `preferred` if installed, otherwise returns `fallback`.
pub fn resolve_font_face<'a>(preferred: &'a str, fallback: &'a str) -> &'a str {
    if has_font_family(preferred) {
        preferred
    } else {
        fallback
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
