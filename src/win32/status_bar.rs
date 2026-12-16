//! DPI-scaled dark-mode-aware owner-drawn responsive status bar.

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, GetTextExtentPoint32W, LineTo, MoveToEx, SelectObject,
    SetBkMode, SetTextColor, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, HDC, PS_SOLID, SRCCOPY, TRANSPARENT,
};

use crate::win32::fluent_draw::fill_and_stroke_round_rect;
use crate::win32::theme::{Palette, UiFonts};
use crate::win32::to_wide;
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::encoding::{Encoding, LineEnding, TextStats};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusNoticeKind {
    Info,
    Warning,
    Loading,
}

pub struct StatusNotice {
    pub text: String,
    pub warning: bool,
    pub created_at: std::time::Instant,
}

impl StatusNotice {
    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warning: false,
            created_at: std::time::Instant::now(),
        }
    }

    pub fn warn(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warning: true,
            created_at: std::time::Instant::now(),
        }
    }
}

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
    pub notice: Option<(&'a str, StatusNoticeKind)>,
}

fn draw_vsep(hdc: HDC, x: i32, h: i32, color: u32) {
    let y1 = (h / 4).max(4);
    let y2 = (h - y1).max(y1 + 2);
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, color);
        let old = SelectObject(hdc, pen);
        MoveToEx(hdc, x, y1, std::ptr::null_mut());
        LineTo(hdc, x, y2);
        SelectObject(hdc, old);
        DeleteObject(pen);
    }
}

fn measure_text_w(hdc: HDC, wide: &[u16]) -> i32 {
    let mut sz = SIZE { cx: 0, cy: 0 };
    let len = wide.len().saturating_sub(1) as i32;
    if len > 0 {
        unsafe {
            GetTextExtentPoint32W(hdc, wide.as_ptr(), len, &mut sz);
        }
    }
    sz.cx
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

        let left_segments: Vec<String> = if let Some((msg, kind)) = info.notice {
            let formatted = match kind {
                StatusNoticeKind::Warning => format!("! {msg}"),
                StatusNoticeKind::Info => format!("✓ {msg}"),
                StatusNoticeKind::Loading => msg.to_owned(),
            };
            vec![formatted]
        } else if w >= wide_left {
            vec![
                format!(
                    "Ln {}, Col {}",
                    format_with_commas(info.line),
                    format_with_commas(info.col)
                ),
                format!(
                    "{} {}, {} {}, {} min read",
                    chars_str, char_unit, words_str, word_unit, info.stats.reading_minutes
                ),
            ]
        } else {
            vec![
                format!(
                    "Ln {}, Col {}",
                    format_with_commas(info.line),
                    format_with_commas(info.col)
                ),
                format!("{} {}", chars_str, char_unit),
            ]
        };

        let mut right_segments: Vec<String> = Vec::with_capacity(6);
        if info.auto_save {
            right_segments.push("Auto-Save".to_owned());
        }
        if info.follow_tail {
            right_segments.push("Tail".to_owned());
        }
        if info.read_only {
            right_segments.push("RO".to_owned());
        }
        right_segments.push(format!("{}%", info.zoom_percent));
        right_segments.push(
            if w >= wide_right {
                info.eol.display_name()
            } else {
                info.eol.short_name()
            }
            .to_owned(),
        );
        right_segments.push(info.encoding.display_name().to_owned());

        let sep_gap = scale_dp(9, dpi);
        let badge_pad_x = scale_dp(6, dpi);
        let badge_w_wide = to_wide(info.badge);
        let badge_text_w = measure_text_w(mem_dc, &badge_w_wide);
        let badge_pill_w = (badge_text_w + badge_pad_x * 2).max(scale_dp(24, dpi));
        let badge_h = (h - scale_dp(8, dpi)).max(scale_dp(14, dpi));
        let badge_top = (h - badge_h) / 2;

        // Measure right side (badge pill + hairline-separated metadata segments)
        let right_wides: Vec<(Vec<u16>, i32)> = right_segments
            .iter()
            .map(|s| {
                let wide = to_wide(s);
                let tw = measure_text_w(mem_dc, &wide);
                (wide, tw)
            })
            .collect();
        let total_right_needed = badge_pill_w
            + right_wides
                .iter()
                .map(|(_, tw)| sep_gap * 2 + 1 + *tw)
                .sum::<i32>();

        let inner_w = (w - pad_x * 2).max(1);
        let max_right_w = ((inner_w * 58) / 100).max(scale_dp(80, dpi));
        let right_w = total_right_needed.min(max_right_w);
        let right_left = (w - pad_x - right_w).max(pad_x + gap);
        let left_right = (right_left - gap).max(pad_x + scale_dp(24, dpi));

        // Paint left side with crisp 1px vertical hairline separators
        let left_color = match info.notice {
            Some((_, StatusNoticeKind::Warning)) => palette.alert_warning,
            Some((_, StatusNoticeKind::Info)) => palette.accent,
            Some((_, StatusNoticeKind::Loading)) | None => palette.text_muted,
        };
        SetTextColor(mem_dc, left_color);
        let mut lx = pad_x;
        for (idx, seg) in left_segments.iter().enumerate() {
            if idx > 0 {
                if lx + sep_gap * 2 + 1 >= left_right {
                    break;
                }
                lx += sep_gap;
                draw_vsep(mem_dc, lx, h, palette.border);
                lx += 1 + sep_gap;
            }
            let sw = to_wide(seg);
            let tw = measure_text_w(mem_dc, &sw);
            let seg_right = (lx + tw + scale_dp(2, dpi)).min(left_right);
            if seg_right <= lx {
                break;
            }
            let mut seg_r = RECT {
                left: lx,
                top: 1,
                right: seg_right,
                bottom: h,
            };
            DrawTextW(
                mem_dc,
                sw.as_ptr(),
                -1,
                &mut seg_r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            lx = seg_right;
        }

        // Paint right side right-to-left: encoding, EOL, zoom, flags, then subtle rounded badge pill
        SetTextColor(mem_dc, palette.text_muted);
        let mut rx = w - pad_x;
        for (idx, (wide, tw)) in right_wides.iter().enumerate().rev() {
            let seg_l = (rx - *tw).max(right_left);
            if seg_l >= rx {
                break;
            }
            let mut seg_r = RECT {
                left: seg_l,
                top: 1,
                right: rx,
                bottom: h,
            };
            DrawTextW(
                mem_dc,
                wide.as_ptr(),
                -1,
                &mut seg_r,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            rx = seg_l;
            if idx > 0 || rx - sep_gap * 2 - 1 - badge_pill_w >= right_left {
                let sep_x = rx - sep_gap - 1;
                if sep_x > right_left {
                    draw_vsep(mem_dc, sep_x, h, palette.border);
                    rx = sep_x - sep_gap;
                } else {
                    break;
                }
            }
        }
        if rx - badge_pill_w >= right_left {
            let pill_r = RECT {
                left: rx - badge_pill_w,
                top: badge_top,
                right: rx,
                bottom: badge_top + badge_h,
            };
            fill_and_stroke_round_rect(
                mem_dc,
                pill_r,
                palette.window_bg,
                palette.border,
                scale_dp(4, dpi).max(2),
            );
            let mut text_r = pill_r;
            DrawTextW(
                mem_dc,
                badge_w_wide.as_ptr(),
                -1,
                &mut text_r,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | 1, // DT_CENTER = 1
            );
        }

        SelectObject(mem_dc, old_f);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
