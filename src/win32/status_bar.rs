//! DPI-scaled dark-mode-aware owner-drawn responsive status bar.

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, GetTextExtentPoint32W, LineTo, MoveToEx, SelectObject,
    SetBkMode, SetTextColor, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, HDC, PS_SOLID, SRCCOPY, TRANSPARENT,
};

use crate::win32::theme::{Palette, UiFonts};
use crate::win32::to_wide;
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::encoding::{Encoding, LineEnding, TextStats};

pub struct StatusInfo<'a> {
    pub line: usize,
    pub col: usize,
    pub stats: TextStats,
    pub zoom_percent: i32,
    pub eol: LineEnding,
    pub encoding: Encoding,
    pub badge: &'a str,
    pub auto_save: bool,
    pub follow_tail: bool,
    pub read_only: bool,
    pub notice: Option<(&'a str, bool)>,
}

fn format_with_commas(n: usize) -> String {
    let digits = n.to_string();
    let len = digits.len();
    if len <= 3 {
        return digits;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn pluralize<'a>(n: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if n == 1 {
        singular
    } else {
        plural
    }
}

/// Paints the DPI-scaled dark-mode-aware owner-drawn responsive status bar.
pub fn paint_status_bar(
    hdc: HDC,
    rect: RECT,
    palette: &Palette,
    fonts: &UiFonts,
    metrics: &LayoutMetrics,
    info: &StatusInfo<'_>,
) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let dpi = metrics.dpi;
    let pad_x = scale_dp(12, dpi);
    let gap = scale_dp(10, dpi);
    let wide_left = scale_dp(640, dpi);
    let wide_right = scale_dp(520, dpi);
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg = CreateSolidBrush(palette.surface_bg);
        FillRect(mem_dc, &local, bg);
        DeleteObject(bg);

        let pen = CreatePen(PS_SOLID, 1, palette.border);
        let old_p = SelectObject(mem_dc, pen);
        MoveToEx(mem_dc, 0, 0, std::ptr::null_mut());
        LineTo(mem_dc, w, 0);
        SelectObject(mem_dc, old_p);
        DeleteObject(pen);

        let old_f = SelectObject(mem_dc, fonts.small);
        SetBkMode(mem_dc, TRANSPARENT as i32);
        SetTextColor(mem_dc, palette.text_muted);

        let chars_str = format_with_commas(info.stats.chars);
        let words_str = format_with_commas(info.stats.words);
        let char_unit = pluralize(info.stats.chars, "character", "characters");
        let word_unit = pluralize(info.stats.words, "word", "words");

        let left_text = if let Some((msg, is_warn)) = info.notice {
            if is_warn {
                format!("! {msg}")
            } else {
                format!("✓ {msg}")
            }
        } else if w >= wide_left {
            format!(
                "Ln {}, Col {}   |   {} {}, {} {}, {} min read",
                format_with_commas(info.line),
                format_with_commas(info.col),
                chars_str,
                char_unit,
                words_str,
                word_unit,
                info.stats.reading_minutes
            )
        } else {
            format!(
                "Ln {}, Col {}   |   {} {}",
                format_with_commas(info.line),
                format_with_commas(info.col),
                chars_str,
                char_unit
            )
        };

        if let Some((_, is_warn)) = info.notice {
            SetTextColor(
                mem_dc,
                if is_warn {
                    palette.alert_warning
                } else {
                    palette.accent
                },
            );
        }

        let right_text = if w >= wide_right {
            let auto_seg = if info.auto_save {
                "   |   Auto-Save"
            } else {
                ""
            };
            let tail_seg = if info.follow_tail { "   |   Tail" } else { "" };
            let ro_seg = if info.read_only { "   |   RO" } else { "" };
            format!(
                "[{}]{}{}{}   |   {}%   |   {}   |   {}",
                info.badge,
                auto_seg,
                tail_seg,
                ro_seg,
                info.zoom_percent,
                info.eol.display_name(),
                info.encoding.display_name()
            )
        } else {
            let auto_seg = if info.auto_save { " Auto-Save" } else { "" };
            let tail_seg = if info.follow_tail { " Tail" } else { "" };
            let ro_seg = if info.read_only { " RO" } else { "" };
            format!(
                "[{}]{}{}{} {}% {} {}",
                info.badge,
                auto_seg,
                tail_seg,
                ro_seg,
                info.zoom_percent,
                info.eol.short_name(),
                info.encoding.display_name()
            )
        };

        let lw = to_wide(&left_text);
        let rw = to_wide(&right_text);
        let mut r_sz = SIZE { cx: 0, cy: 0 };
        let rw_len = rw.len().saturating_sub(1) as i32;
        if rw_len > 0 {
            GetTextExtentPoint32W(mem_dc, rw.as_ptr(), rw_len, &mut r_sz);
        }

        // Dynamic right allocation: never crowd left below 40% width, and ellipsize both if needed.
        let inner_w = (w - pad_x * 2).max(1);
        let max_right_w = ((inner_w * 55) / 100).max(scale_dp(80, dpi));
        let right_w = r_sz.cx.min(max_right_w);
        let right_left = (w - pad_x - right_w).max(pad_x + gap);
        let left_right = (right_left - gap).max(pad_x + scale_dp(24, dpi));

        let mut left_r = RECT {
            left: pad_x,
            top: 1,
            right: left_right,
            bottom: h,
        };
        let mut right_r = RECT {
            left: right_left,
            top: 1,
            right: w - pad_x,
            bottom: h,
        };

        DrawTextW(
            mem_dc,
            lw.as_ptr(),
            -1,
            &mut left_r,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SetTextColor(mem_dc, palette.text_muted);
        DrawTextW(
            mem_dc,
            rw.as_ptr(),
            -1,
            &mut right_r,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        SelectObject(mem_dc, old_f);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
