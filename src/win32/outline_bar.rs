//! Native Win32 collapsible Document Outline / Table of Contents left sidebar.
//! Fully DPI-scaled via `LayoutMetrics`, using cached `UiFonts`, distinct H1–H6 indents,
//! hover feedback, active accent indicator pill, and crisp `control_stroke` scrollbar thumb.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, LineTo, MoveToEx, RoundRect, SelectObject, SetBkMode,
    SetTextColor, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, HDC, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};

use crate::win32::theme::{Palette, UiFonts};
use crate::win32::to_wide;
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::reader::OutlineEntry;

#[derive(Default)]
pub struct OutlineBarState {
    pub scroll_y: i32,
    pub content_height: i32,
    pub hovered_line: Option<usize>,
    hits: Vec<(RECT, usize)>,
}

impl OutlineBarState {
    pub fn scroll_by(&mut self, delta: i32, viewport_h: i32, metrics: &LayoutMetrics) {
        let body_h = (viewport_h - metrics.outline_header_h).max(1);
        let max_scroll = (self.content_height - body_h).max(0);
        self.scroll_y = (self.scroll_y + delta).clamp(0, max_scroll);
    }

    pub fn clamp_scroll(&mut self, viewport_h: i32, metrics: &LayoutMetrics) {
        let body_h = (viewport_h - metrics.outline_header_h).max(1);
        let max_scroll = (self.content_height - body_h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, max_scroll);
    }

    /// Returns the 1-based `source_line` if `(x, y)` hits an outline entry.
    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        for (r, line) in &self.hits {
            if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
                return Some(*line);
            }
        }
        None
    }
}

pub struct OutlinePaintCtx<'a> {
    pub entries: &'a [OutlineEntry],
    pub active_source_line: usize,
    pub palette: &'a Palette,
    pub fonts: &'a UiFonts,
    pub metrics: &'a LayoutMetrics,
}

/// Paints the collapsible Document Outline sidebar into `rect`.
pub fn paint_outline_bar(
    hdc: HDC,
    rect: RECT,
    state: &mut OutlineBarState,
    ctx: &OutlinePaintCtx<'_>,
) {
    let entries = ctx.entries;
    let active_source_line = ctx.active_source_line;
    let palette = ctx.palette;
    let fonts = ctx.fonts;
    let metrics = ctx.metrics;
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let dpi = metrics.dpi;
    let hdr_h = metrics.outline_header_h;
    let row_h = metrics.outline_row_h;
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    state.hits.clear();
    state.content_height = (entries.len() as i32) * row_h + scale_dp(16, dpi);
    state.clamp_scroll(h, metrics);

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg = CreateSolidBrush(palette.outline_bg);
        FillRect(mem_dc, &local, bg);
        DeleteObject(bg);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let old_font = SelectObject(mem_dc, fonts.small_semibold);
        let pad_x = scale_dp(8, dpi);
        let radius = scale_dp(6, dpi);

        if entries.is_empty() {
            SelectObject(mem_dc, fonts.small);
            SetTextColor(mem_dc, palette.text_muted);
            let mut empty_r = RECT {
                left: scale_dp(14, dpi),
                top: hdr_h + scale_dp(12, dpi),
                right: w - scale_dp(12, dpi),
                bottom: hdr_h + scale_dp(36, dpi),
            };
            let empty_w = to_wide("No headings or sections");
            DrawTextW(
                mem_dc,
                empty_w.as_ptr(),
                -1,
                &mut empty_r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        } else {
            let active_idx = entries
                .iter()
                .rposition(|e| e.source_line <= active_source_line)
                .unwrap_or(0);

            for (idx, entry) in entries.iter().enumerate() {
                let top = hdr_h + scale_dp(6, dpi) + (idx as i32) * row_h - state.scroll_y;
                let bottom = top + row_h - scale_dp(2, dpi);
                if bottom < hdr_h || top > h {
                    continue;
                }

                let is_active = idx == active_idx;
                let is_hovered = state.hovered_line == Some(entry.source_line);
                let row_r = RECT {
                    left: pad_x,
                    top,
                    right: w - scale_dp(10, dpi),
                    bottom,
                };
                if is_active || is_hovered {
                    let fill = if is_active {
                        palette.outline_active_bg
                    } else {
                        palette.hover_bg
                    };
                    let act_brush = CreateSolidBrush(fill);
                    let act_pen = CreatePen(PS_SOLID, 1, fill);
                    let ob = SelectObject(mem_dc, act_brush);
                    let op = SelectObject(mem_dc, act_pen);
                    RoundRect(
                        mem_dc,
                        row_r.left,
                        row_r.top,
                        row_r.right,
                        row_r.bottom,
                        radius,
                        radius,
                    );
                    SelectObject(mem_dc, ob);
                    SelectObject(mem_dc, op);
                    DeleteObject(act_brush);
                    DeleteObject(act_pen);

                    if is_active {
                        let bar_w = scale_dp(3, dpi).max(2);
                        let bar_pad = scale_dp(6, dpi);
                        let bar_r = RECT {
                            left: row_r.left + scale_dp(2, dpi),
                            top: row_r.top + bar_pad,
                            right: row_r.left + scale_dp(2, dpi) + bar_w,
                            bottom: row_r.bottom - bar_pad,
                        };
                        let accent_b = CreateSolidBrush(palette.accent);
                        FillRect(mem_dc, &bar_r, accent_b);
                        DeleteObject(accent_b);
                    }
                }

                // Break-UI #11: distinct indents for H1 through H6
                let indent_dp = match entry.level {
                    1 => 0,
                    2 => 10,
                    3 => 20,
                    4 => 30,
                    5 => 40,
                    _ => 48,
                };
                let indent = scale_dp(indent_dp, dpi);
                let font = if entry.level <= 1 || is_active {
                    fonts.ui_semibold
                } else if entry.level == 2 {
                    fonts.ui
                } else {
                    fonts.small
                };
                SelectObject(mem_dc, font);
                SetTextColor(
                    mem_dc,
                    if is_active {
                        palette.accent
                    } else if entry.level <= 2 {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    },
                );

                let mut text_r = RECT {
                    left: row_r.left + scale_dp(10, dpi) + indent,
                    top: row_r.top,
                    right: row_r.right - scale_dp(6, dpi),
                    bottom: row_r.bottom,
                };
                if text_r.right > text_r.left {
                    let tw = to_wide(&entry.title);
                    DrawTextW(
                        mem_dc,
                        tw.as_ptr(),
                        -1,
                        &mut text_r,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                    );
                }

                let hit_top = top.max(hdr_h);
                if bottom > hit_top {
                    state.hits.push((
                        RECT {
                            left: rect.left + row_r.left,
                            top: rect.top + hit_top,
                            right: rect.left + row_r.right,
                            bottom: rect.top + bottom.min(h),
                        },
                        entry.source_line,
                    ));
                }
            }
        }

        // Sticky header overlay
        let hdr_r = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: hdr_h,
        };
        let hdr_bg = CreateSolidBrush(palette.outline_bg);
        FillRect(mem_dc, &hdr_r, hdr_bg);
        DeleteObject(hdr_bg);

        SelectObject(mem_dc, fonts.small_semibold);
        SetTextColor(mem_dc, palette.text_muted);
        let hdr_label = if entries.is_empty() {
            "OUTLINE".to_owned()
        } else {
            format!("OUTLINE ({})", entries.len())
        };
        let mut hdr_text_r = RECT {
            left: scale_dp(14, dpi),
            top: scale_dp(2, dpi),
            right: w - scale_dp(12, dpi),
            bottom: hdr_h - 1,
        };
        let hw = to_wide(&hdr_label);
        DrawTextW(
            mem_dc,
            hw.as_ptr(),
            -1,
            &mut hdr_text_r,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        let border_pen = CreatePen(PS_SOLID, 1, palette.border);
        let old_p = SelectObject(mem_dc, border_pen);
        MoveToEx(mem_dc, scale_dp(10, dpi), hdr_h - 1, std::ptr::null_mut());
        LineTo(mem_dc, w - scale_dp(10, dpi), hdr_h - 1);
        MoveToEx(mem_dc, w - 1, 0, std::ptr::null_mut());
        LineTo(mem_dc, w - 1, h);
        SelectObject(mem_dc, old_p);
        DeleteObject(border_pen);

        // Crisp `control_stroke` scrollbar thumb if overflowing (Break-UI #11)
        let body_h = (h - hdr_h).max(1);
        if state.content_height > body_h {
            let track_pad = scale_dp(4, dpi);
            let track_h = (body_h - track_pad * 2).max(1);
            let min_thumb = scale_dp(24, dpi) as f32;
            let thumb_h = ((body_h as f32 / state.content_height as f32) * track_h as f32)
                .round()
                .clamp(min_thumb, track_h as f32) as i32;
            let max_s = (state.content_height - body_h).max(1);
            let thumb_y = hdr_h
                + track_pad
                + ((state.scroll_y as f32 / max_s as f32) * (track_h - thumb_h) as f32) as i32;
            let sb_w = scale_dp(4, dpi).max(3);
            let sb_b = CreateSolidBrush(palette.control_stroke);
            let sb_r = RECT {
                left: w - scale_dp(2, dpi) - sb_w,
                top: thumb_y,
                right: w - scale_dp(2, dpi),
                bottom: thumb_y + thumb_h,
            };
            FillRect(mem_dc, &sb_r, sb_b);
            DeleteObject(sb_b);
        }

        SelectObject(mem_dc, old_font);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
