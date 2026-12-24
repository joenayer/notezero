//! DPI scaling, theme/font/brush lifecycle, pane geometry, child layout, and tab switching
//! for `AppState`.

use windows_sys::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, InvalidateRect};
use windows_sys::Win32::UI::Controls::EM_SETMARGINS;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, MoveWindow, SendMessageW, SetWindowPos, ShowWindow, EC_LEFTMARGIN,
    EC_RIGHTMARGIN, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOW, WM_SETFONT,
};

use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};

use crate::win32::app::{AppState, TabState};
use crate::win32::tab_bar::visible_tab_slots;
use crate::win32::theme::{
    apply_control_theme, apply_dark_titlebar, create_editor_font, enable_dark_mode_menus, Palette,
    ReaderFonts, UiFonts,
};

impl AppState {
    #[inline(never)]
    pub(crate) fn window_dpi(&self) -> u32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            self.dpi.max(96)
        } else {
            dpi
        }
    }

    pub(crate) fn apply_editor_margins(&self) {
        if self.editor.is_null() {
            return;
        }
        let margin = (scale_dp(16, self.dpi).clamp(4, 255)) as usize;
        let lparam = (margin | (margin << 16)) as LPARAM;
        unsafe {
            SendMessageW(
                self.editor,
                EM_SETMARGINS,
                (EC_LEFTMARGIN | EC_RIGHTMARGIN) as WPARAM,
                lparam,
            );
        }
    }

    pub(crate) fn rebuild_fonts_and_brushes(&mut self) {
        let dpi = self.window_dpi();
        self.dpi = dpi;
        self.metrics = LayoutMetrics::for_dpi(dpi);
        let new_ui_fonts = UiFonts::create(dpi);
        let new_reader_fonts = ReaderFonts::create(self.settings.zoom_percent, dpi);
        let new_editor_font = create_editor_font(
            &self.settings.font_name,
            self.settings.font_size,
            self.settings.zoom_percent,
            dpi,
        );
        // Attach new fonts to child HWNDs before dropping/deleting the previous HFONTs.
        self.find_bar.update_font(new_ui_fonts.ui);
        self.find_bar.apply_theme(self.palette.dark);
        let old_editor_font = self.editor_font;
        self.editor_font = new_editor_font;
        unsafe {
            if !self.editor.is_null() {
                SendMessageW(self.editor, WM_SETFONT, self.editor_font as WPARAM, 1);
                if self.is_richedit {
                    crate::win32::source_highlight::apply_richedit_theme(
                        self.editor,
                        &self.palette,
                    );
                }
                apply_control_theme(self.editor, self.palette.dark);
                self.apply_editor_margins();
            }
            if !old_editor_font.is_null() {
                DeleteObject(old_editor_font);
            }
            if !self.editor_brush.is_null() {
                DeleteObject(self.editor_brush);
            }
            if !self.surface_brush.is_null() {
                DeleteObject(self.surface_brush);
            }
            self.editor_brush = CreateSolidBrush(self.palette.window_bg);
            self.surface_brush = CreateSolidBrush(self.palette.surface_bg);
        }
        self.ui_fonts = new_ui_fonts;
        self.reader_fonts = new_reader_fonts;
        crate::win32::focus_ui::refresh_band_brushes(self);
    }

    pub(crate) fn client_rect(&self) -> RECT {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        unsafe {
            GetClientRect(self.hwnd, &mut r);
        }
        r
    }

    pub(crate) fn tab_bar_rect(&self) -> RECT {
        let cr = self.client_rect();
        RECT {
            left: cr.left,
            top: cr.top,
            right: cr.right,
            bottom: cr.top + self.metrics.tab_bar_h,
        }
    }

    pub(crate) fn command_bar_rect(&self) -> RECT {
        let cr = self.client_rect();
        let top = cr.top + self.metrics.tab_bar_h;
        RECT {
            left: cr.left,
            top,
            right: cr.right,
            bottom: top + self.metrics.command_bar_h,
        }
    }

    pub(crate) fn status_bar_rect(&self) -> Option<RECT> {
        if !self.settings.status_bar {
            return None;
        }
        let cr = self.client_rect();
        Some(RECT {
            left: cr.left,
            top: (cr.bottom - self.metrics.status_bar_h).max(0),
            right: cr.right,
            bottom: cr.bottom,
        })
    }

    fn content_rect(&self) -> RECT {
        let cr = self.client_rect();
        let top = self.metrics.tab_bar_h
            + self.metrics.command_bar_h
            + self.find_bar.height(&self.metrics);
        let bottom = (cr.bottom
            - if self.settings.status_bar {
                self.metrics.status_bar_h
            } else {
                0
            })
        .max(top + 20);
        RECT {
            left: cr.left,
            top,
            right: cr.right,
            bottom,
        }
    }

    /// Break-UI #6: auto-collapse Outline below 720dp (880dp in Split view).
    pub(crate) fn outline_rect(&self) -> Option<RECT> {
        let area = self.content_rect();
        let min_w = if self.settings.reader_mode == ReaderMode::Split {
            self.metrics.split_outline_auto_collapse_w
        } else {
            self.metrics.outline_auto_collapse_w
        };
        if !self.settings.show_outline || (area.right - area.left) < min_w {
            return None;
        }
        Some(RECT {
            left: area.left,
            top: area.top,
            right: area.left + self.metrics.outline_w,
            bottom: area.bottom,
        })
    }

    pub(crate) fn main_pane_rect(&self) -> RECT {
        let area = self.content_rect();
        let left = if self.outline_rect().is_some() {
            area.left + self.metrics.outline_w
        } else {
            area.left
        };
        RECT {
            left,
            top: area.top,
            right: area.right,
            bottom: area.bottom,
        }
    }

    pub(crate) fn split_divider_rect(&self) -> Option<RECT> {
        if self.settings.reader_mode != ReaderMode::Split {
            return None;
        }
        let area = self.main_pane_rect();
        let w = (area.right - area.left).max(1);
        let div_w = scale_dp(4, self.dpi).max(4);
        let ratio = self.split_ratio.clamp(0.25, 0.75);
        let split_x = area.left + ((w as f32) * ratio).round() as i32;
        let left = (split_x - div_w / 2).clamp(area.left, (area.right - div_w).max(area.left));
        Some(RECT {
            left,
            top: area.top,
            right: (left + div_w).min(area.right),
            bottom: area.bottom,
        })
    }

    pub(crate) fn reader_rect(&self) -> Option<RECT> {
        let area = self.main_pane_rect();
        match self.settings.reader_mode {
            ReaderMode::Source => None,
            ReaderMode::Reader => Some(area),
            ReaderMode::Split => {
                let left = self
                    .split_divider_rect()
                    .map_or((area.left + area.right) / 2, |d| d.right);
                Some(RECT {
                    left,
                    top: area.top,
                    right: area.right,
                    bottom: area.bottom,
                })
            }
        }
    }

    pub(crate) fn bookmark_gutter_rect(&self) -> Option<RECT> {
        if self.settings.reader_mode == ReaderMode::Reader {
            return None;
        }
        let gw = crate::win32::bookmarks_ui::bookmark_gutter_width(self);
        if gw <= 0 {
            return None;
        }
        let area = self.main_pane_rect();
        Some(RECT {
            left: area.left,
            top: area.top,
            right: (area.left + gw).min(area.right),
            bottom: area.bottom,
        })
    }

    pub(crate) fn editor_pane_rect(&self) -> RECT {
        let area = self.main_pane_rect();
        let left = self.bookmark_gutter_rect().map_or(area.left, |g| g.right);
        let right = match self.settings.reader_mode {
            ReaderMode::Split => self
                .split_divider_rect()
                .map_or((area.left + area.right) / 2, |d| d.left),
            _ => area.right,
        };
        RECT {
            left,
            top: area.top,
            right: right.max(left + 1),
            bottom: area.bottom,
        }
    }

    #[inline(never)]
    pub(crate) fn layout_children(&mut self) {
        let cr = self.client_rect();
        let slots = visible_tab_slots(self.tab_bar_rect(), self.tabs.len(), &self.metrics);
        self.tab_bar
            .ensure_visible(self.active, slots, self.tabs.len());

        if self.find_bar.visible {
            let fb_top = self.metrics.tab_bar_h + self.metrics.command_bar_h;
            self.find_bar.layout(
                RECT {
                    left: cr.left,
                    top: fb_top,
                    right: cr.right,
                    bottom: fb_top + self.find_bar.height(&self.metrics),
                },
                &self.metrics,
            );
        }
        let area = self.main_pane_rect();
        let h = (area.bottom - area.top).max(1);
        let ed = self.editor_pane_rect();
        let ed_w = (ed.right - ed.left).max(1);
        unsafe {
            match self.settings.reader_mode {
                ReaderMode::Source | ReaderMode::Split => {
                    MoveWindow(self.editor, ed.left, ed.top, ed_w, h, 1);
                    ShowWindow(self.editor, SW_SHOW);
                }
                ReaderMode::Reader => {
                    ShowWindow(self.editor, SW_HIDE);
                }
            }
        }
        self.tab_mut().reader.clamp_scroll(h);
        crate::win32::focus_ui::update_focus_overlays(self);
    }

    #[inline(never)]
    pub(crate) fn invalidate(&self) {
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    pub(crate) fn refresh_theme_from_settings(&mut self) {
        self.palette = Palette::for_settings(self.settings.theme, self.settings.accent_mode);
        enable_dark_mode_menus(self.palette.dark);
        apply_dark_titlebar(self.hwnd, self.palette.dark);
        self.rebuild_fonts_and_brushes();
        self.refresh_menus();
        self.invalidate();
    }

    pub(crate) fn apply_theme(&mut self, mode: ThemeMode) {
        self.settings.theme = mode;
        self.refresh_theme_from_settings();
    }

    pub(crate) fn apply_accent_mode(&mut self, accent_mode: AccentMode) {
        self.settings.accent_mode = accent_mode;
        self.refresh_theme_from_settings();
    }

    pub(crate) fn set_reader_mode(&mut self, mode: ReaderMode) {
        self.sync_from_editor();
        self.settings.reader_mode = mode;
        self.parity.sync_guard.reset();
        self.refresh_menus();
        self.layout_children();
        self.invalidate();
    }

    pub(crate) fn new_tab(&mut self) {
        self.sync_from_editor();
        self.parity.multi_cursor.clear();
        crate::win32::multicursor_ui::sync_editor_mc_prop(self);
        self.tabs.push(TabState::new_empty(&self.settings));
        self.active = self.tabs.len() - 1;
        self.parity.sync_guard.reset();
        self.load_active_tab_into_editor();
        self.layout_children();
        self.invalidate();
    }

    pub(crate) fn select_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() || idx == self.active {
            return;
        }
        self.sync_from_editor();
        self.parity.multi_cursor.clear();
        crate::win32::multicursor_ui::sync_editor_mc_prop(self);
        self.active = idx;
        self.parity.sync_guard.reset();
        self.load_active_tab_into_editor();
        self.layout_children();
        self.invalidate();
    }

    pub(crate) fn handle_dpi_changed(&mut self, new_dpi: u32, suggested: Option<RECT>) {
        if new_dpi > 0 {
            self.dpi = new_dpi;
        }
        if let Some(r) = suggested {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    std::ptr::null_mut(),
                    r.left,
                    r.top,
                    (r.right - r.left).max(100),
                    (r.bottom - r.top).max(100),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        self.rebuild_fonts_and_brushes();
        self.layout_children();
        self.invalidate();
    }
}
