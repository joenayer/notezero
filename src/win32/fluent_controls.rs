//! Reusable Fluent 2 owner-drawn controls (segmented buttons, toggle switches, push buttons,
//! and ellipsized labels) for the native Win32 Settings dialog.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, SelectObject, SetTextColor, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC, HFONT,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};

use crate::win32::fluent_draw::{
    fill_and_stroke_round_rect, fill_circle, fill_round_rect, stroke_round_rect,
};
use crate::win32::theme::{Palette, UiFonts};
use crate::win32::to_wide;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsHit {
    #[default]
    None,
    Theme(ThemeMode),
    Accent(AccentMode),
    ViewMode(ReaderMode),
    WordWrap,
    Outline,
    SyncScroll,
    AutoSave,
    FontDec,
    FontInc,
    ChooseFont,
    Close,
}

pub(crate) struct HitItem {
    pub(crate) rect: RECT,
    pub(crate) hit: SettingsHit,
}

pub(crate) struct DrawCtx<'a> {
    pub(crate) hdc: HDC,
    pub(crate) palette: &'a Palette,
    pub(crate) fonts: &'a UiFonts,
    pub(crate) hover: SettingsHit,
    pub(crate) pressed: SettingsHit,
    pub(crate) dpi: u32,
    pub(crate) hits: &'a mut Vec<HitItem>,
}

impl DrawCtx<'_> {
    pub(crate) fn segmented(
        &mut self,
        track: RECT,
        options: &[(&str, SettingsHit)],
        selected: SettingsHit,
    ) {
        let p = self.palette;
        let rad = scale_dp(5, self.dpi);
        fill_and_stroke_round_rect(self.hdc, track, p.surface_subtle, p.border, rad);

        let count = options.len().max(1) as i32;
        let total_w = (track.right - track.left).max(1);
        let seg_w = total_w / count;
        let inset = scale_dp(2, self.dpi).max(1);
        let thumb_rad = scale_dp(4, self.dpi);

        for (idx, &(label, hit)) in options.iter().enumerate() {
            let left = track.left + (idx as i32) * seg_w;
            let right = if idx + 1 == options.len() {
                track.right
            } else {
                left + seg_w
            };
            let cell = RECT {
                left,
                top: track.top,
                right,
                bottom: track.bottom,
            };
            self.hits.push(HitItem { rect: cell, hit });

            let thumb = RECT {
                left: left + inset,
                top: track.top + inset,
                right: right - inset,
                bottom: track.bottom - inset,
            };
            let is_sel = hit == selected;
            if is_sel {
                fill_and_stroke_round_rect(
                    self.hdc,
                    thumb,
                    p.tab_active_bg,
                    p.control_stroke,
                    thumb_rad,
                );
            } else if self.pressed == hit {
                fill_round_rect(self.hdc, thumb, p.pressed_bg, thumb_rad);
            } else if self.hover == hit {
                fill_round_rect(self.hdc, thumb, p.hover_bg, thumb_rad);
            }
            let font = if is_sel {
                self.fonts.small_semibold
            } else {
                self.fonts.small
            };
            let fg = if is_sel {
                p.accent
            } else if self.hover == hit {
                p.text_primary
            } else {
                p.text_muted
            };
            draw_label(self.hdc, thumb, label, font, fg, DT_CENTER);
        }
    }

    pub(crate) fn toggle_row(
        &mut self,
        row: RECT,
        label: &str,
        state_txt: &str,
        on: bool,
        hit: SettingsHit,
    ) {
        let p = self.palette;
        let switch_w = scale_dp(40, self.dpi);
        let switch_h = scale_dp(20, self.dpi);
        let switch_top = row.top + ((row.bottom - row.top) - switch_h) / 2;
        let switch_r = RECT {
            left: row.right - switch_w,
            top: switch_top,
            right: row.right,
            bottom: switch_top + switch_h,
        };
        let hit_r = RECT {
            left: row.right - switch_w - scale_dp(48, self.dpi),
            top: row.top,
            right: row.right,
            bottom: row.bottom,
        };
        self.hits.push(HitItem { rect: hit_r, hit });

        draw_label(
            self.hdc,
            RECT {
                left: row.left,
                top: row.top,
                right: hit_r.left - scale_dp(8, self.dpi),
                bottom: row.bottom,
            },
            label,
            self.fonts.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        draw_label(
            self.hdc,
            RECT {
                left: hit_r.left,
                top: row.top,
                right: switch_r.left - scale_dp(8, self.dpi),
                bottom: row.bottom,
            },
            state_txt,
            self.fonts.small,
            if on { p.accent } else { p.text_muted },
            DT_RIGHT,
        );

        let pill_rad = (switch_h / 2).max(4);
        if on {
            fill_round_rect(self.hdc, switch_r, p.accent, pill_rad);
        } else {
            let bg = if self.pressed == hit {
                p.pressed_bg
            } else if self.hover == hit {
                p.hover_bg
            } else {
                p.surface_subtle
            };
            fill_round_rect(self.hdc, switch_r, bg, pill_rad);
            stroke_round_rect(self.hdc, switch_r, p.control_stroke, pill_rad, 1.0);
        }

        let thumb_d = scale_dp(12, self.dpi).max(8);
        let pad = (switch_h - thumb_d) / 2;
        let cx = if on {
            switch_r.right - pad - thumb_d / 2
        } else {
            switch_r.left + pad + thumb_d / 2
        };
        let cy = (switch_r.top + switch_r.bottom) / 2;
        let thumb_color = if on {
            p.primary_button_fg()
        } else {
            p.text_muted
        };
        fill_circle(self.hdc, cx, cy, thumb_d, thumb_color);
    }

    pub(crate) fn button(
        &mut self,
        r: RECT,
        label: &str,
        primary: bool,
        hit: SettingsHit,
        radius: i32,
    ) {
        let p = self.palette;
        self.hits.push(HitItem { rect: r, hit });
        if primary {
            let fg = p.primary_button_fg();
            fill_round_rect(self.hdc, r, p.accent, radius);
            if self.pressed == hit {
                stroke_round_rect(self.hdc, r, fg, radius, 1.5);
            } else if self.hover == hit {
                stroke_round_rect(self.hdc, r, p.text_primary, radius, 1.25);
            }
            draw_label(self.hdc, r, label, self.fonts.ui_semibold, fg, DT_CENTER);
        } else {
            let bg = if self.pressed == hit {
                p.pressed_bg
            } else if self.hover == hit {
                p.hover_bg
            } else {
                p.tab_active_bg
            };
            fill_and_stroke_round_rect(self.hdc, r, bg, p.control_stroke, radius);
            draw_label(
                self.hdc,
                r,
                label,
                self.fonts.small,
                p.text_primary,
                DT_CENTER,
            );
        }
    }
}

pub(crate) const fn rc(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

pub(crate) fn draw_label(hdc: HDC, mut r: RECT, text: &str, font: HFONT, color: u32, align: u32) {
    let w = to_wide(text);
    unsafe {
        SelectObject(hdc, font);
        SetTextColor(hdc, color);
        DrawTextW(
            hdc,
            w.as_ptr(),
            -1,
            &mut r,
            align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
}
