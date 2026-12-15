//! Native Win32 collapsible Document Outline / Table of Contents left sidebar (~210px wide).
//! Double-buffered ClearType GDI paint on the Fluent `#F7F9FC` (Light) / `#23262B` (Dark)
//! surface with level indentation, `#0067C0` active indicator pill, scroll, and hit-testing.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush,
    DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW,
    FillRect, HDC, LineTo, MoveToEx, PS_SOLID, RoundRect, SRCCOPY, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};

use crate::win32::theme::Palette;
use crate::win32::to_wide;
use rustypad::core::reader::OutlineEntry;

pub const OUTLINE_WIDTH: i32 = 210;
const HEADER_HEIGHT: i32 = 34;
const ROW_HEIGHT: i32 = 28;

#[derive(Default)]
pub struct OutlineBarState {
    pub scroll_y: i32,
    pub content_height: i32,
    hits: Vec<(RECT, usize)>,
}

impl OutlineBarState {
    pub fn scroll_by(&mut self, delta: i32, viewport_h: i32) {
        let body_h = (viewport_h - HEADER_HEIGHT).max(1);
        let max_scroll = (self.content_height - body_h).max(0);
        self.scroll_y = (self.scroll_y + delta).clamp(0, max_scroll);
    }

    pub fn clamp_scroll(&mut self, viewport_h: i32) {
        let body_h = (viewport_h - HEADER_HEIGHT).max(1);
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

/// Paints the collapsible Document Outline sidebar into `rect`.
pub fn paint_outline_bar(
    hdc: HDC,
    rect: RECT,
    entries: &[OutlineEntry],
    active_source_line: usize,
    state: &mut OutlineBarState,
    palette: &Palette,
) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    state.hits.clear();
    state.content_height = (entries.len() as i32) * ROW_HEIGHT + 16;
    state.clamp_scroll(h);

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg = CreateSolidBrush(palette.outline_bg);
        FillRect(mem_dc, &local, bg);
        DeleteObject(bg);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let face = to_wide("Segoe UI");
        let hdr_font = CreateFontW(-11, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let h1_font = CreateFontW(-13, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let item_font = CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let sub_font = CreateFontW(-12, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
        let old_font = SelectObject(mem_dc, hdr_font);

        // Entries list (drawn first, then header overlays top cleanly)
        if entries.is_empty() {
            SelectObject(mem_dc, sub_font);
            SetTextColor(mem_dc, palette.text_muted);
            let mut empty_r = RECT {
                left: 14,
                top: HEADER_HEIGHT + 12,
                right: w - 12,
                bottom: HEADER_HEIGHT + 36,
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
                let top = HEADER_HEIGHT + 6 + (idx as i32) * ROW_HEIGHT - state.scroll_y;
                let bottom = top + ROW_HEIGHT - 2;
                if bottom < HEADER_HEIGHT || top > h {
                    continue;
                }

                let is_active = idx == active_idx;
                let row_r = RECT {
                    left: 8,
                    top,
                    right: w - 10,
                    bottom,
                };
                if is_active {
                    let act_brush = CreateSolidBrush(palette.outline_active_bg);
                    let act_pen = CreatePen(PS_SOLID, 1, palette.outline_active_bg);
                    let ob = SelectObject(mem_dc, act_brush);
                    let op = SelectObject(mem_dc, act_pen);
                    RoundRect(
                        mem_dc,
                        row_r.left,
                        row_r.top,
                        row_r.right,
                        row_r.bottom,
                        6,
                        6,
                    );
                    SelectObject(mem_dc, ob);
                    SelectObject(mem_dc, op);
                    DeleteObject(act_brush);
                    DeleteObject(act_pen);

                    // Windows 11 Fluent 3px left accent indicator pill
                    let bar_r = RECT {
                        left: row_r.left + 2,
                        top: row_r.top + 5,
                        right: row_r.left + 5,
                        bottom: row_r.bottom - 5,
                    };
                    let accent_b = CreateSolidBrush(palette.accent);
                    FillRect(mem_dc, &bar_r, accent_b);
                    DeleteObject(accent_b);
                }

                let indent = match entry.level {
                    1 => 0,
                    2 => 10,
                    3 => 20,
                    _ => 28,
                };
                let font = if entry.level <= 1 || is_active {
                    h1_font
                } else if entry.level == 2 {
                    item_font
                } else {
                    sub_font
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
                    left: row_r.left + 10 + indent,
                    top: row_r.top,
                    right: row_r.right - 6,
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

                // Store screen-relative hit rect
                let hit_top = top.max(HEADER_HEIGHT);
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
            bottom: HEADER_HEIGHT,
        };
        let hdr_bg = CreateSolidBrush(palette.outline_bg);
        FillRect(mem_dc, &hdr_r, hdr_bg);
        DeleteObject(hdr_bg);

        SelectObject(mem_dc, hdr_font);
        SetTextColor(mem_dc, palette.text_muted);
        let hdr_label = if entries.is_empty() {
            "OUTLINE".to_owned()
        } else {
            format!("OUTLINE ({})", entries.len())
        };
        let mut hdr_text_r = RECT {
            left: 14,
            top: 2,
            right: w - 12,
            bottom: HEADER_HEIGHT - 1,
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
        // Header bottom hairline
        MoveToEx(mem_dc, 10, HEADER_HEIGHT - 1, std::ptr::null_mut());
        LineTo(mem_dc, w - 10, HEADER_HEIGHT - 1);
        // Right sidebar border
        MoveToEx(mem_dc, w - 1, 0, std::ptr::null_mut());
        LineTo(mem_dc, w - 1, h);
        SelectObject(mem_dc, old_p);
        DeleteObject(border_pen);

        // Subtle scrollbar thumb if overflowing
        let body_h = (h - HEADER_HEIGHT).max(1);
        if state.content_height > body_h {
            let track_h = body_h - 8;
            let thumb_h = ((body_h as f32 / state.content_height as f32) * track_h as f32)
                .round()
                .clamp(20.0, track_h as f32) as i32;
            let max_s = (state.content_height - body_h).max(1);
            let thumb_y = HEADER_HEIGHT
                + 4
                + ((state.scroll_y as f32 / max_s as f32) * (track_h - thumb_h) as f32) as i32;
            let sb_b = CreateSolidBrush(palette.border);
            let sb_r = RECT {
                left: w - 5,
                top: thumb_y,
                right: w - 2,
                bottom: thumb_y + thumb_h,
            };
            FillRect(mem_dc, &sb_r, sb_b);
            DeleteObject(sb_b);
        }

        SelectObject(mem_dc, old_font);
        DeleteObject(hdr_font);
        DeleteObject(h1_font);
        DeleteObject(item_font);
        DeleteObject(sub_font);

        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
