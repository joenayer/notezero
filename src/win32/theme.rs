//! Unified Windows 11 Fluent 2 theme palettes (derived from `design_tokens::SemanticPalette`),
//! Windows DWM system accent & backdrop integration, cached per-DPI optical-size fonts
//! (`UiFonts`, `ReaderFonts`), and `uxtheme.dll` Dark Mode control theming.

use std::ffi::c_void;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, HFONT,
    LOGFONTW, TEXTMETRICW,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

use crate::win32::to_wide;
use notezero::core::design_tokens::{contrast_ratio, scale_dp, Rgb, SemanticPalette, TypeScale};
use notezero::core::reader::DocSpan;
use notezero::core::settings::{AccentMode, ThemeMode};

/// Complete Windows 11 Fluent 2 color palette (Win32 `COLORREF`s) derived from `SemanticPalette`.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub semantic: SemanticPalette,
    pub window_bg: u32,
    pub surface_bg: u32,
    pub surface_subtle: u32,
    pub pane_bg: u32,
    pub tab_strip_bg: u32,
    pub tab_active_bg: u32,
    pub outline_bg: u32,
    pub outline_active_bg: u32,
    pub callout_bg: u32,
    pub hover_bg: u32,
    pub pressed_bg: u32,
    pub text_primary: u32,
    pub text_muted: u32,
    pub border: u32,
    pub control_stroke: u32,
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
    /// Builds a Win32 `Palette` directly from a pure-Rust `SemanticPalette`.
    pub const fn from_semantic(s: SemanticPalette) -> Self {
        Self {
            dark: s.dark,
            semantic: s,
            window_bg: s.canvas_bg.to_colorref(),
            surface_bg: s.mica_base.to_colorref(),
            surface_subtle: s.code_bg.to_colorref(),
            pane_bg: s.pane_bg.to_colorref(),
            tab_strip_bg: s.mica_base.to_colorref(),
            tab_active_bg: if s.dark {
                s.code_bg.to_colorref()
            } else {
                s.canvas_bg.to_colorref()
            },
            outline_bg: s.pane_bg.to_colorref(),
            outline_active_bg: s.outline_active_bg.to_colorref(),
            callout_bg: s.callout_bg.to_colorref(),
            hover_bg: s.hover_bg.to_colorref(),
            pressed_bg: s.pressed_bg.to_colorref(),
            text_primary: s.text_primary.to_colorref(),
            text_muted: s.text_secondary.to_colorref(),
            border: s.divider.to_colorref(),
            control_stroke: s.control_stroke.to_colorref(),
            accent: s.accent.to_colorref(),
            accent_fg: s.accent_fg.to_colorref(),
            code_bg: s.code_bg.to_colorref(),
            table_stripe_bg: s.table_stripe_bg.to_colorref(),
            find_highlight_bg: s.find_highlight_bg.to_colorref(),
            alert_note: s.alert_note.to_colorref(),
            alert_tip: s.alert_tip.to_colorref(),
            alert_important: s.alert_important.to_colorref(),
            alert_warning: s.alert_warning.to_colorref(),
            alert_caution: s.alert_caution.to_colorref(),
            diff_add_bg: s.diff_add_bg.to_colorref(),
            diff_del_bg: s.diff_del_bg.to_colorref(),
            pill_ok_bg: s.pill_ok_bg.to_colorref(),
            pill_ok_fg: s.pill_ok_fg.to_colorref(),
            pill_warn_bg: s.pill_warn_bg.to_colorref(),
            pill_warn_fg: s.pill_warn_fg.to_colorref(),
            pill_err_bg: s.pill_err_bg.to_colorref(),
            pill_err_fg: s.pill_err_fg.to_colorref(),
            pill_info_bg: s.pill_info_bg.to_colorref(),
            pill_info_fg: s.pill_info_fg.to_colorref(),
        }
    }

    /// Resolves `ThemeMode` + `AccentMode`, applying WCAG-clamped Windows DWM accent when enabled.
    pub fn for_settings(mode: ThemeMode, accent_mode: AccentMode) -> Self {
        let mut sem = SemanticPalette::for_theme(mode, is_system_dark_mode());
        if accent_mode == AccentMode::System {
            if let Some(sys_accent) = read_system_accent() {
                sem = sem.with_system_accent(sys_accent);
            }
        }
        Self::from_semantic(sem)
    }

    /// Returns a luminance-safe foreground color for text on `self.accent` (>= 4.5:1 contrast).
    pub fn primary_button_fg(&self) -> u32 {
        let accent = self.semantic.accent;
        if contrast_ratio(self.semantic.accent_fg, accent) >= 4.5 {
            return self.accent_fg;
        }
        let white = Rgb::new(255, 255, 255);
        let dark_ink = Rgb::new(18, 18, 18);
        if contrast_ratio(white, accent) >= contrast_ratio(dark_ink, accent) {
            white.to_colorref()
        } else {
            dark_ink.to_colorref()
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

/// Reads Windows DWM `AccentColor` DWORD (`0xAABBGGRR`) from `HKCU\Software\Microsoft\Windows\DWM`.
pub fn read_system_accent() -> Option<Rgb> {
    let subkey = to_wide("Software\\Microsoft\\Windows\\DWM");
    let value_name = to_wide("AccentColor");
    let mut data: u32 = 0;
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
    if status != 0 {
        return None;
    }
    let r = (data & 0xFF) as u8;
    let g = ((data >> 8) & 0xFF) as u8;
    let b = ((data >> 16) & 0xFF) as u8;
    Some(Rgb::new(r, g, b))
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

/// Applies `DarkMode_Explorer` or `Explorer` visual theme to native child controls (`EDIT`,
/// `BUTTON`, `FindBar`) via dynamic `uxtheme.dll!SetWindowTheme` so scrollbars & borders match.
pub fn apply_control_theme(hwnd: HWND, is_dark: bool) {
    if hwnd.is_null() {
        return;
    }
    type SetWindowThemeFn = unsafe extern "system" fn(HWND, *const u16, *const u16) -> i32;

    let dll = to_wide("uxtheme.dll");
    let hmod = unsafe { LoadLibraryW(dll.as_ptr()) };
    if hmod.is_null() {
        return;
    }
    let proc = unsafe { GetProcAddress(hmod, c"SetWindowTheme".as_ptr().cast::<u8>()) };
    let Some(func_ptr) = proc else {
        return;
    };
    let set_theme: SetWindowThemeFn = unsafe { std::mem::transmute(func_ptr) };
    let subapp = to_wide(if is_dark {
        "DarkMode_Explorer"
    } else {
        "Explorer"
    });
    unsafe {
        let _ = set_theme(hwnd, subapp.as_ptr(), std::ptr::null());
    }
}

/// Enables Windows 10/11 dark-mode popup menu support via `uxtheme.dll` ordinal 135
/// (`SetPreferredAppMode(AllowDark)`). Safe no-op if unavailable.
pub fn enable_dark_mode_menus(is_dark: bool) {
    type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
    type FlushMenuThemesFn = unsafe extern "system" fn();

    let dll = to_wide("uxtheme.dll");
    let hmod = unsafe { LoadLibraryW(dll.as_ptr()) };
    if hmod.is_null() {
        return;
    }
    // Ordinal 135 = SetPreferredAppMode (1 = AllowDark, 2 = ForceDark, 3 = ForceLight)
    let ord135 = 135usize as *const u8;
    if let Some(p) = unsafe { GetProcAddress(hmod, ord135) } {
        let set_mode: SetPreferredAppModeFn = unsafe { std::mem::transmute(p) };
        let mode = if is_dark { 2 } else { 3 };
        unsafe {
            let _ = set_mode(mode);
        }
    }
    // Ordinal 136 = FlushMenuThemes
    let ord136 = 136usize as *const u8;
    if let Some(p) = unsafe { GetProcAddress(hmod, ord136) } {
        let flush: FlushMenuThemesFn = unsafe { std::mem::transmute(p) };
        unsafe {
            flush();
        }
    }
}

unsafe extern "system" fn font_probe_cb(
    _lf: *const LOGFONTW,
    _tm: *const TEXTMETRICW,
    _font_type: u32,
    lparam: LPARAM,
) -> i32 {
    if lparam != 0 {
        let found = unsafe { &mut *(lparam as *mut bool) };
        *found = true;
    }
    0 // stop enumeration on first match
}

fn is_font_installed(face: &str) -> bool {
    let hdc = unsafe { GetDC(std::ptr::null_mut()) };
    if hdc.is_null() {
        return false;
    }
    let mut lf: LOGFONTW = unsafe { std::mem::zeroed() };
    lf.lfCharSet = DEFAULT_CHARSET;
    let wide = to_wide(face);
    let copy_len = wide.len().min(lf.lfFaceName.len());
    lf.lfFaceName[..copy_len].copy_from_slice(&wide[..copy_len]);

    let mut found = false;
    unsafe {
        EnumFontFamiliesExW(
            hdc,
            &lf,
            Some(font_probe_cb),
            (&mut found as *mut bool) as LPARAM,
            0,
        );
        ReleaseDC(std::ptr::null_mut(), hdc);
    }
    found
}

fn resolve_font_face<'a>(primary: &'a str, fallback: &'a str) -> Vec<u16> {
    if is_font_installed(primary) {
        to_wide(primary)
    } else {
        to_wide(fallback)
    }
}

fn make_font(face: &[u16], px_height: i32, weight: i32, italic: u32, strike: u32) -> HFONT {
    let h = -(px_height.max(8));
    unsafe {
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
            5, // CLEARTYPE_QUALITY
            0,
            face.as_ptr(),
        )
    }
}

/// Creates the Win32 `EDIT` control monospace/user font scaled for `zoom_percent` and `dpi`.
pub fn create_editor_font(face_name: &str, pt: i32, zoom_percent: i32, dpi: u32) -> HFONT {
    let eff_dpi = if dpi == 0 { 96 } else { dpi } as i32;
    let scaled_pt = (pt as f32 * (zoom_percent.clamp(25, 500) as f32 / 100.0))
        .round()
        .clamp(7.0, 96.0) as i32;
    let height = ((scaled_pt * eff_dpi) / 72).max(9);
    let face = if face_name.eq_ignore_ascii_case("Cascadia Mono") {
        let ts = TypeScale::canonical();
        resolve_font_face(ts.mono_font.0, ts.mono_font.1)
    } else {
        to_wide(face_name)
    };
    make_font(&face, height, 400, 0, 0)
}

/// Cached per-DPI chrome fonts (`Segoe UI Variable`, `Cascadia Mono`, `Segoe Fluent Icons`
/// with automatic Windows 10 fallbacks). Built once per DPI change — NEVER inside `WM_PAINT`.
pub struct UiFonts {
    pub ui: HFONT,
    pub ui_semibold: HFONT,
    pub small: HFONT,
    pub small_semibold: HFONT,
    pub icon: HFONT,
    pub icon_small: HFONT,
    pub mono: HFONT,
}

impl UiFonts {
    pub fn create(dpi: u32) -> Self {
        let ts = TypeScale::canonical();
        let text_face = resolve_font_face(ts.text_font.0, ts.text_font.1);
        let small_face = resolve_font_face(ts.small_font.0, ts.small_font.1);
        let mono_face = resolve_font_face(ts.mono_font.0, ts.mono_font.1);
        let icon_face = resolve_font_face(ts.icon_font.0, ts.icon_font.1);

        let ui_px = ts.ui.scaled_px(dpi, 100);
        let small_px = ts.small.scaled_px(dpi, 100);
        let mono_px = ts.code.scaled_px(dpi, 100);
        let icon_px = scale_dp(14, dpi).max(11);
        let icon_small_px = scale_dp(10, dpi).max(9);

        Self {
            ui: make_font(&text_face, ui_px, 400, 0, 0),
            ui_semibold: make_font(&text_face, ui_px, 600, 0, 0),
            small: make_font(&small_face, small_px, 400, 0, 0),
            small_semibold: make_font(&small_face, small_px, 600, 0, 0),
            icon: make_font(&icon_face, icon_px, 400, 0, 0),
            icon_small: make_font(&icon_face, icon_small_px, 400, 0, 0),
            mono: make_font(&mono_face, mono_px, 400, 0, 0),
        }
    }
}

impl Drop for UiFonts {
    fn drop(&mut self) {
        unsafe {
            for f in [
                self.ui,
                self.ui_semibold,
                self.small,
                self.small_semibold,
                self.icon,
                self.icon_small,
                self.mono,
            ] {
                if !f.is_null() {
                    DeleteObject(f);
                }
            }
        }
    }
}

/// Cached optical-size ClearType font family scaled by zoom and DPI for the Reader View.
/// Built once per DPI or zoom change — NEVER inside `WM_PAINT`.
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
    pub icon: HFONT,
}

impl ReaderFonts {
    pub fn create(zoom_percent: i32, dpi: u32) -> Self {
        let ts = TypeScale::canonical();
        let display_face = resolve_font_face(ts.display_font.0, ts.display_font.1);
        let text_face = resolve_font_face(ts.text_font.0, ts.text_font.1);
        let small_face = resolve_font_face(ts.small_font.0, ts.small_font.1);
        let mono_face = resolve_font_face(ts.mono_font.0, ts.mono_font.1);
        let icon_face = resolve_font_face(ts.icon_font.0, ts.icon_font.1);

        let body_px = ts.body.scaled_px(dpi, zoom_percent);
        let icon_px = ts.small.scaled_px(dpi, zoom_percent);

        Self {
            body: make_font(&text_face, body_px, 400, 0, 0),
            bold: make_font(&text_face, body_px, 700, 0, 0),
            italic: make_font(&text_face, body_px, 400, 1, 0),
            bold_italic: make_font(&text_face, body_px, 700, 1, 0),
            strike: make_font(&text_face, body_px, 400, 0, 1),
            code: make_font(&mono_face, ts.code.scaled_px(dpi, zoom_percent), 400, 0, 0),
            h1: make_font(&display_face, ts.h1.scaled_px(dpi, zoom_percent), 700, 0, 0),
            h2: make_font(&display_face, ts.h2.scaled_px(dpi, zoom_percent), 700, 0, 0),
            h3: make_font(&text_face, ts.h3.scaled_px(dpi, zoom_percent), 600, 0, 0),
            h4: make_font(&text_face, ts.h4.scaled_px(dpi, zoom_percent), 600, 0, 0),
            small: make_font(
                &small_face,
                ts.small.scaled_px(dpi, zoom_percent),
                600,
                0,
                0,
            ),
            icon: make_font(&icon_face, icon_px, 400, 0, 0),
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
                self.icon,
            ] {
                if !f.is_null() {
                    DeleteObject(f);
                }
            }
        }
    }
}
