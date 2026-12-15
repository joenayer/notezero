//! Owner-drawn double-buffered tab strip with semantic format badge pills
//! (`MD`/`CSV`/`JSON`/`LOG`/`DIFF`), Warm Copper-Rust active tab indicator,
//! dirty dot, close button (`×`), new tab (`+`), and responsive `Reader | Split | Source` pill.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
    DrawTextW, FillRect, HDC, LineTo, MoveToEx, PS_SOLID, RoundRect, SRCCOPY, SelectObject,
    SetBkMode, SetTextColor, TRANSPARENT,
};

use rustypad::core::settings::ReaderMode;
use crate::win32::theme::{Palette, resolve_font_face};
use crate::win32::to_wide;

pub const TAB_BAR_HEIGHT: i32 = 38;
const PILL_WIDTH_FULL: i32 = 198;
const PILL_WIDTH_COMPACT: i32 = 126;
const ADD_BTN_WIDTH: i32 = 32;

#[derive(Debug, Clone)]
pub struct TabSummary {
    pub title: String,
    pub badge: &'static str,
    pub dirty: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabHit {
    None,
    SelectTab(usize),
    CloseTab(usize),
    NewTab,
    SetMode(ReaderMode),
}

struct TabLayout {
    tab_rects: Vec<RECT>,
    close_rects: Vec<RECT>,
    add_rect: RECT,
    pill_container: RECT,
    pill_rects: [(ReaderMode, RECT); 3],
    compact_pill: bool,
}

fn compute_layout(rect: RECT, tab_count: usize) -> TabLayout {
    let width = (rect.right - rect.left).max(0);
    let compact_pill = width < 560;
    let pill_w = if compact_pill {
        PILL_WIDTH_COMPACT
    } else {
        PILL_WIDTH_FULL
    };
    let pill_right = rect.right - 8;
    let pill_left = (pill_right - pill_w).max(rect.left + 80);
    let seg_w = (pill_right - pill_left) / 3;
    let pill_top = rect.top + 6;
    let pill_bottom = rect.bottom - 6;

    let pill_container = RECT {
        left: pill_left - 2,
        top: pill_top - 1,
        right: pill_right + 2,
        bottom: pill_bottom + 1,
    };

    let pill_rects = [
        (
            ReaderMode::Reader,
            RECT {
                left: pill_left,
                top: pill_top,
                right: pill_left + seg_w,
                bottom: pill_bottom,
            },
        ),
        (
            ReaderMode::Split,
            RECT {
                left: pill_left + seg_w,
                top: pill_top,
                right: pill_left + seg_w * 2,
                bottom: pill_bottom,
            },
        ),
        (
            ReaderMode::Source,
            RECT {
                left: pill_left + seg_w * 2,
                top: pill_top,
                right: pill_right,
                bottom: pill_bottom,
            },
        ),
    ];

    let avail_tabs_w = (pill_left - rect.left - ADD_BTN_WIDTH - 16).max(60);
    let tab_w = if tab_count == 0 {
        160
    } else {
        (avail_tabs_w / tab_count as i32).clamp(96, 214)
    };

    let mut tab_rects = Vec::with_capacity(tab_count);
    let mut close_rects = Vec::with_capacity(tab_count);
    let mut x = rect.left + 6;
    for _ in 0..tab_count {
        let tr = RECT {
            left: x,
            top: rect.top + 4,
            right: x + tab_w - 3,
            bottom: rect.bottom,
        };
        let cr = RECT {
            left: tr.right - 22,
            top: tr.top + 6,
            right: tr.right - 4,
            bottom: tr.bottom - 6,
        };
        tab_rects.push(tr);
        close_rects.push(cr);
        x += tab_w;
    }

    let add_rect = RECT {
        left: x + 2,
        top: rect.top + 6,
        right: (x + 2 + ADD_BTN_WIDTH).min(pill_left - 6),
        bottom: rect.bottom - 6,
    };

    TabLayout {
        tab_rects,
        close_rects,
        add_rect,
        pill_container,
        pill_rects,
        compact_pill,
    }
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Hit-tests a click at `(x, y)` inside the tab strip rectangle.
pub fn hit_test_tab_bar(rect: RECT, tab_count: usize, x: i32, y: i32) -> TabHit {
    if !pt_in_rect(rect, x, y) {
        return TabHit::None;
    }
    let layout = compute_layout(rect, tab_count);
    for (mode, r) in layout.pill_rects {
        if pt_in_rect(r, x, y) {
            return TabHit::SetMode(mode);
        }
    }
    if pt_in_rect(layout.add_rect, x, y) {
        return TabHit::NewTab;
    }
    for (i, cr) in layout.close_rects.iter().enumerate() {
        if pt_in_rect(*cr, x, y) {
            return TabHit::CloseTab(i);
        }
    }
    for (i, tr) in layout.tab_rects.iter().enumerate() {
        if pt_in_rect(*tr, x, y) {
            return TabHit::SelectTab(i);
        }
    }
    TabHit::None
}

/// Double-buffered ClearType owner-draw paint of the tab strip.
pub fn paint_tab_bar(
    hdc: HDC,
    rect: RECT,
    tabs: &[TabSummary],
    mode: ReaderMode,
    palette: &Palette,
) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let local_rect = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let layout = compute_layout(local_rect, tabs.len());

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg_brush = CreateSolidBrush(palette.tab_strip_bg);
        FillRect(mem_dc, &local_rect, bg_brush);
        DeleteObject(bg_brush);

        let ui_name = resolve_font_face("Segoe UI Variable Text", "Segoe UI");
        let font_face = to_wide(ui_name);
        let font = CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, font_face.as_ptr());
        let bold_font = CreateFontW(-11, 0, 0, 0, 700, 0, 0, 0, 0, 0, 0, 5, 0, font_face.as_ptr());
        let pill_bold = CreateFontW(-12, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 5, 0, font_face.as_ptr());
        let old_font = SelectObject(mem_dc, font);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let border_pen = CreatePen(PS_SOLID, 1, palette.border);
        let old_pen = SelectObject(mem_dc, border_pen);

        // Draw tabs
        for (i, tab) in tabs.iter().enumerate() {
            let tr = layout.tab_rects[i];
            let tab_bg = if tab.active {
                palette.tab_active_bg
            } else {
                palette.tab_strip_bg
            };
            let brush = CreateSolidBrush(tab_bg);
            let old_b = SelectObject(mem_dc, brush);
            RoundRect(mem_dc, tr.left, tr.top, tr.right, tr.bottom + 6, 8, 8);
            SelectObject(mem_dc, old_b);
            DeleteObject(brush);

            // Warm Copper-Rust top accent indicator on active tab
            if tab.active {
                let accent_bar = RECT {
                    left: tr.left + 8,
                    top: tr.top + 1,
                    right: tr.right - 8,
                    bottom: tr.top + 3,
                };
                let ab = CreateSolidBrush(palette.accent_pill_bg);
                FillRect(mem_dc, &accent_bar, ab);
                DeleteObject(ab);
            }

            // Semantic format badge pill (MD, CSV, JSON, LOG, DIFF, TXT)
            let badge_w = if tab.badge.len() >= 4 { 38 } else { 32 };
            let mut badge_rect = RECT {
                left: tr.left + 7,
                top: tr.top + 8,
                right: (tr.left + 7 + badge_w).min(tr.right - 26),
                bottom: tr.bottom - 7,
            };
            let (badge_bg, badge_fg) = palette.badge_colors(tab.badge);
            let badge_pen = CreatePen(PS_SOLID, 1, badge_bg);
            let badge_brush = CreateSolidBrush(badge_bg);
            let old_bp = SelectObject(mem_dc, badge_pen);
            let old_bb = SelectObject(mem_dc, badge_brush);
            RoundRect(
                mem_dc,
                badge_rect.left,
                badge_rect.top,
                badge_rect.right,
                badge_rect.bottom,
                5,
                5,
            );
            SelectObject(mem_dc, old_bp);
            SelectObject(mem_dc, old_bb);
            DeleteObject(badge_pen);
            DeleteObject(badge_brush);

            SelectObject(mem_dc, bold_font);
            SetTextColor(mem_dc, badge_fg);
            let badge_wstr = to_wide(tab.badge);
            DrawTextW(
                mem_dc,
                badge_wstr.as_ptr(),
                -1,
                &mut badge_rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            // Tab title + dirty dot
            SelectObject(mem_dc, font);
            SetTextColor(
                mem_dc,
                if tab.active {
                    palette.text_primary
                } else {
                    palette.text_muted
                },
            );
            let label = if tab.dirty {
                format!("● {}", tab.title)
            } else {
                tab.title.clone()
            };
            let mut title_rect = RECT {
                left: badge_rect.right + 6,
                top: tr.top + 2,
                right: layout.close_rects[i].left - 2,
                bottom: tr.bottom - 2,
            };
            if title_rect.right > title_rect.left {
                let title_w = to_wide(&label);
                DrawTextW(
                    mem_dc,
                    title_w.as_ptr(),
                    -1,
                    &mut title_rect,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }

            // Close button ×
            let mut cr = layout.close_rects[i];
            SetTextColor(mem_dc, palette.text_muted);
            let close_w = to_wide("×");
            DrawTextW(
                mem_dc,
                close_w.as_ptr(),
                -1,
                &mut cr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // New tab '+' button
        let mut add_r = layout.add_rect;
        if add_r.right > add_r.left {
            SetTextColor(mem_dc, palette.text_primary);
            let plus_w = to_wide("+");
            DrawTextW(
                mem_dc,
                plus_w.as_ptr(),
                -1,
                &mut add_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Segmented pill outer track
        let track_brush = CreateSolidBrush(palette.card_bg);
        let old_tb = SelectObject(mem_dc, track_brush);
        RoundRect(
            mem_dc,
            layout.pill_container.left,
            layout.pill_container.top,
            layout.pill_container.right,
            layout.pill_container.bottom,
            8,
            8,
        );
        SelectObject(mem_dc, old_tb);
        DeleteObject(track_brush);

        // Responsive segmented pill: Reader | Split | Source
        for (seg_mode, mut r) in layout.pill_rects {
            let selected = seg_mode == mode;
            if selected {
                let seg_pen = CreatePen(PS_SOLID, 1, palette.accent_pill_bg);
                let brush = CreateSolidBrush(palette.accent_pill_bg);
                let old_sp = SelectObject(mem_dc, seg_pen);
                let old_b = SelectObject(mem_dc, brush);
                RoundRect(mem_dc, r.left, r.top, r.right, r.bottom, 6, 6);
                SelectObject(mem_dc, old_sp);
                SelectObject(mem_dc, old_b);
                DeleteObject(seg_pen);
                DeleteObject(brush);
            }

            SelectObject(mem_dc, if selected { pill_bold } else { font });
            SetTextColor(
                mem_dc,
                if selected {
                    palette.accent_fg
                } else {
                    palette.text_muted
                },
            );
            let label = match (seg_mode, layout.compact_pill) {
                (ReaderMode::Reader, false) => "Reader",
                (ReaderMode::Split, false) => "Split",
                (ReaderMode::Source, false) => "Source",
                (ReaderMode::Reader, true) => "Read",
                (ReaderMode::Split, true) => "Split",
                (ReaderMode::Source, true) => "Src",
            };
            let lw = to_wide(label);
            DrawTextW(
                mem_dc,
                lw.as_ptr(),
                -1,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Bottom hairline divider
        MoveToEx(mem_dc, 0, h - 1, std::ptr::null_mut());
        LineTo(mem_dc, w, h - 1);

        SelectObject(mem_dc, old_pen);
        DeleteObject(border_pen);
        SelectObject(mem_dc, old_font);
        DeleteObject(font);
        DeleteObject(bold_font);
        DeleteObject(pill_bold);

        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
