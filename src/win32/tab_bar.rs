//! Owner-drawn double-buffered Windows 11 Fluent 2 tab strip with DPI-scaled layout,
//! Segoe Fluent Icons glyphs, horizontal tab overflow scroll, middle-truncated filenames,
//! hover/pressed states, 1-click Copy Rich Text, and a unified Fluent 2 segmented mode pill.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, LineTo, MoveToEx, SelectObject, SetBkMode, SetTextColor,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, PS_SOLID,
    SRCCOPY, TRANSPARENT,
};

use crate::win32::fluent_draw::{fill_and_stroke_round_rect, fill_circle, fill_round_rect};
use crate::win32::theme::{Palette, UiFonts};
use crate::win32::to_wide;
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::settings::ReaderMode;

const GLYPH_OUTLINE: &str = "\u{E8FD}";
const GLYPH_COPY: &str = "\u{E8C8}";
const GLYPH_ADD: &str = "\u{E710}";
const GLYPH_CLOSE: &str = "\u{E711}";
const GLYPH_CHEVRON_LEFT: &str = "\u{E76B}";
const GLYPH_CHEVRON_RIGHT: &str = "\u{E76C}";

#[derive(Debug, Clone)]
pub struct TabSummary {
    pub title: String,
    pub badge: &'static str,
    pub dirty: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabHit {
    #[default]
    None,
    ToggleOutline,
    CopyRichText,
    ScrollLeft,
    ScrollRight,
    SelectTab(usize),
    CloseTab(usize),
    NewTab,
    SetMode(ReaderMode),
}

#[derive(Default)]
pub struct TabBarState {
    pub scroll_offset: usize,
    pub hover: TabHit,
    pub pressed: TabHit,
}

impl TabBarState {
    pub fn scroll_by(&mut self, delta: isize, visible_slots: usize, tab_count: usize) -> bool {
        let slots = visible_slots.max(1);
        let max_off = tab_count.saturating_sub(slots);
        let next = (self.scroll_offset as isize + delta).clamp(0, max_off as isize) as usize;
        let changed = next != self.scroll_offset;
        self.scroll_offset = next;
        changed
    }

    pub fn ensure_visible(&mut self, active: usize, visible_slots: usize, tab_count: usize) {
        if tab_count == 0 {
            self.scroll_offset = 0;
            return;
        }
        let slots = visible_slots.max(1);
        if active < self.scroll_offset {
            self.scroll_offset = active;
        } else if active >= self.scroll_offset + slots {
            self.scroll_offset = active + 1 - slots;
        }
        let max_off = tab_count.saturating_sub(slots);
        if self.scroll_offset > max_off {
            self.scroll_offset = max_off;
        }
    }
}

struct VisibleTabRect {
    index: usize,
    tab_rect: RECT,
    close_rect: RECT,
}

struct TabLayout {
    outline_rect: RECT,
    scroll_left_rect: Option<RECT>,
    scroll_right_rect: Option<RECT>,
    visible_tabs: Vec<VisibleTabRect>,
    visible_slots: usize,
    add_rect: RECT,
    copy_rich_rect: RECT,
    pill_track_rect: RECT,
    pill_rects: [(ReaderMode, RECT); 3],
    compact: bool,
}

fn compute_layout(
    rect: RECT,
    tab_count: usize,
    scroll_offset: usize,
    metrics: &LayoutMetrics,
) -> TabLayout {
    let dpi = metrics.dpi;
    let width = (rect.right - rect.left).max(0);
    let compact = width < metrics.compact_tab_breakpoint;

    let pad_x = scale_dp(8, dpi);
    let gap = scale_dp(6, dpi);
    let btn_h = metrics.min_hit_target.min((rect.bottom - rect.top).max(1));
    let btn_top = rect.top + ((rect.bottom - rect.top) - btn_h) / 2;
    let btn_bottom = btn_top + btn_h;

    let outline_w = if compact {
        metrics.min_hit_target
    } else {
        scale_dp(86, dpi).max(metrics.min_hit_target)
    };
    let copy_w = if compact {
        metrics.min_hit_target
    } else {
        scale_dp(96, dpi).max(metrics.min_hit_target)
    };
    let pill_w = if compact {
        scale_dp(126, dpi)
    } else {
        scale_dp(198, dpi)
    };
    let add_w = metrics.min_hit_target;
    let scroll_btn_w = metrics.min_hit_target;

    let outline_rect = RECT {
        left: rect.left + pad_x,
        top: btn_top,
        right: rect.left + pad_x + outline_w,
        bottom: btn_bottom,
    };

    let pill_right = rect.right - pad_x;
    let pill_left = (pill_right - pill_w).max(outline_rect.right + scale_dp(72, dpi));
    let pill_track_rect = RECT {
        left: pill_left,
        top: btn_top,
        right: pill_right,
        bottom: btn_bottom,
    };
    let seg_w = (pill_right - pill_left) / 3;
    let pill_rects = [
        (
            ReaderMode::Reader,
            RECT {
                left: pill_left,
                top: btn_top,
                right: pill_left + seg_w,
                bottom: btn_bottom,
            },
        ),
        (
            ReaderMode::Split,
            RECT {
                left: pill_left + seg_w,
                top: btn_top,
                right: pill_left + seg_w * 2,
                bottom: btn_bottom,
            },
        ),
        (
            ReaderMode::Source,
            RECT {
                left: pill_left + seg_w * 2,
                top: btn_top,
                right: pill_right,
                bottom: btn_bottom,
            },
        ),
    ];

    let copy_rich_rect = RECT {
        left: (pill_left - gap - copy_w).max(outline_rect.right + scale_dp(40, dpi)),
        top: btn_top,
        right: (pill_left - gap).max(outline_rect.right + scale_dp(40, dpi)),
        bottom: btn_bottom,
    };

    let tabs_zone_left = outline_rect.right + gap;
    let tabs_zone_right = (copy_rich_rect.left - gap).max(tabs_zone_left);
    let min_tab_w = scale_dp(96, dpi);
    let max_tab_w = scale_dp(216, dpi);
    let total_avail = (tabs_zone_right - tabs_zone_left - add_w - gap).max(0);
    let overflowing = tab_count > 1 && (tab_count as i32) * min_tab_w > total_avail;

    let (tabs_start, tabs_end, scroll_left_rect, scroll_right_rect) = if overflowing {
        let sl = RECT {
            left: tabs_zone_left,
            top: btn_top,
            right: (tabs_zone_left + scroll_btn_w).min(tabs_zone_right),
            bottom: btn_bottom,
        };
        let sr_right = (tabs_zone_right - add_w - scale_dp(4, dpi)).max(sl.right);
        let sr = RECT {
            left: (sr_right - scroll_btn_w).max(sl.right),
            top: btn_top,
            right: sr_right,
            bottom: btn_bottom,
        };
        (
            sl.right + scale_dp(2, dpi),
            (sr.left - scale_dp(2, dpi)).max(sl.right),
            Some(sl),
            Some(sr),
        )
    } else {
        (
            tabs_zone_left,
            (tabs_zone_right - add_w - scale_dp(4, dpi)).max(tabs_zone_left),
            None,
            None,
        )
    };

    let avail_tabs_w = (tabs_end - tabs_start).max(0);
    let visible_slots = if tab_count == 0 || avail_tabs_w <= 0 {
        1
    } else if overflowing {
        (avail_tabs_w / min_tab_w).max(1) as usize
    } else {
        tab_count
    };
    let clamped_offset = scroll_offset.min(tab_count.saturating_sub(visible_slots));
    let shown_count = tab_count.saturating_sub(clamped_offset).min(visible_slots);
    let tab_w = if shown_count == 0 {
        scale_dp(160, dpi)
    } else {
        (avail_tabs_w / shown_count as i32).clamp(scale_dp(72, dpi), max_tab_w)
    };

    let tab_top = rect.top + scale_dp(4, dpi);
    let close_w = metrics
        .min_hit_target
        .min((tab_w / 3).max(scale_dp(24, dpi)));
    let mut visible_tabs = Vec::with_capacity(shown_count);
    let mut x = tabs_start;
    for idx in clamped_offset..(clamped_offset + shown_count) {
        let right = (x + tab_w - scale_dp(3, dpi)).min(tabs_end);
        if right <= x + scale_dp(24, dpi) {
            break;
        }
        let tr = RECT {
            left: x,
            top: tab_top,
            right,
            bottom: rect.bottom,
        };
        let cr = RECT {
            left: (tr.right - close_w).max(tr.left + scale_dp(12, dpi)),
            top: btn_top,
            right: tr.right,
            bottom: btn_bottom,
        };
        visible_tabs.push(VisibleTabRect {
            index: idx,
            tab_rect: tr,
            close_rect: cr,
        });
        x += tab_w;
    }

    let add_left = if let Some(sr) = scroll_right_rect {
        sr.right + scale_dp(4, dpi)
    } else {
        (x + scale_dp(2, dpi)).min(tabs_zone_right - add_w)
    };
    let add_rect = RECT {
        left: add_left.max(tabs_zone_left),
        top: btn_top,
        right: (add_left + add_w).min(tabs_zone_right),
        bottom: btn_bottom,
    };

    TabLayout {
        outline_rect,
        scroll_left_rect,
        scroll_right_rect,
        visible_tabs,
        visible_slots,
        add_rect,
        copy_rich_rect,
        pill_track_rect,
        pill_rects,
        compact,
    }
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    r.right > r.left && x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Returns the number of visible tab slots for scrolling/auto-reveal calculations.
pub fn visible_tab_slots(rect: RECT, tab_count: usize, metrics: &LayoutMetrics) -> usize {
    compute_layout(rect, tab_count, 0, metrics).visible_slots
}

/// Hit-tests `(x, y)` inside the tab strip rectangle.
pub fn hit_test_tab_bar(
    rect: RECT,
    tab_count: usize,
    scroll_offset: usize,
    metrics: &LayoutMetrics,
    x: i32,
    y: i32,
) -> TabHit {
    if !pt_in_rect(rect, x, y) {
        return TabHit::None;
    }
    let layout = compute_layout(rect, tab_count, scroll_offset, metrics);
    if pt_in_rect(layout.outline_rect, x, y) {
        return TabHit::ToggleOutline;
    }
    if pt_in_rect(layout.copy_rich_rect, x, y) {
        return TabHit::CopyRichText;
    }
    for (mode, r) in layout.pill_rects {
        if pt_in_rect(r, x, y) {
            return TabHit::SetMode(mode);
        }
    }
    if let Some(sl) = layout.scroll_left_rect {
        if pt_in_rect(sl, x, y) {
            return TabHit::ScrollLeft;
        }
    }
    if let Some(sr) = layout.scroll_right_rect {
        if pt_in_rect(sr, x, y) {
            return TabHit::ScrollRight;
        }
    }
    if pt_in_rect(layout.add_rect, x, y) {
        return TabHit::NewTab;
    }
    for vt in &layout.visible_tabs {
        if pt_in_rect(vt.close_rect, x, y) {
            return TabHit::CloseTab(vt.index);
        }
        if pt_in_rect(vt.tab_rect, x, y) {
            return TabHit::SelectTab(vt.index);
        }
    }
    TabHit::None
}

/// Returns tooltip text for hovered tab strip items (full tab filenames & icon buttons).
pub fn tab_bar_tooltip(hit: TabHit, tabs: &[TabSummary]) -> Option<String> {
    match hit {
        TabHit::ToggleOutline => Some("Toggle Document Outline (Ctrl+Shift+O)".to_owned()),
        TabHit::CopyRichText => Some("Copy Rich Text as HTML (Ctrl+Shift+C)".to_owned()),
        TabHit::NewTab => Some("New Tab (Ctrl+N)".to_owned()),
        TabHit::ScrollLeft => Some("Scroll tabs left".to_owned()),
        TabHit::ScrollRight => Some("Scroll tabs right".to_owned()),
        TabHit::CloseTab(i) => tabs.get(i).map(|t| format!("Close {}", t.title)),
        TabHit::SelectTab(i) => tabs.get(i).map(|t| t.title.clone()),
        TabHit::SetMode(ReaderMode::Reader) => Some("Reader View (Ctrl+1)".to_owned()),
        TabHit::SetMode(ReaderMode::Split) => Some("Split View (Ctrl+2)".to_owned()),
        TabHit::SetMode(ReaderMode::Source) => Some("Source View (Ctrl+3)".to_owned()),
        TabHit::None => None,
    }
}

/// Middle-truncates long tab filenames (e.g. `Q4-Enterprise…v12-final.md`) preserving extension.
fn middle_truncate_filename(name: &str, max_chars: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_chars || max_chars < 6 {
        return name.to_owned();
    }
    let tail_len = (max_chars / 2).clamp(4, 12);
    let head_len = max_chars.saturating_sub(tail_len + 1).max(3);
    if head_len + tail_len + 1 >= chars.len() {
        return name.to_owned();
    }
    let head: String = chars[..head_len].iter().collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    format!("{head}…{tail}")
}

fn fill_pill(hdc: HDC, r: RECT, fill: u32, stroke: u32, radius: i32) {
    if fill == stroke {
        fill_round_rect(hdc, r, fill, radius);
    } else {
        fill_and_stroke_round_rect(hdc, r, fill, stroke, radius);
    }
}

pub struct TabBarPaintCtx<'a> {
    pub tabs: &'a [TabSummary],
    pub mode: ReaderMode,
    pub show_outline: bool,
    pub state: &'a TabBarState,
    pub palette: &'a Palette,
    pub fonts: &'a UiFonts,
    pub metrics: &'a LayoutMetrics,
}

/// Double-buffered ClearType owner-draw paint of the Windows 11 Fluent 2 tab strip.
pub fn paint_tab_bar(hdc: HDC, rect: RECT, ctx: &TabBarPaintCtx<'_>) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let dpi = ctx.metrics.dpi;
    let radius = scale_dp(4, dpi);
    let tab_radius = scale_dp(6, dpi);
    let badge_min_tab_w = scale_dp(120, dpi);
    let local_rect = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let layout = compute_layout(
        local_rect,
        ctx.tabs.len(),
        ctx.state.scroll_offset,
        ctx.metrics,
    );
    let p = ctx.palette;
    let f = ctx.fonts;

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg_brush = CreateSolidBrush(p.tab_strip_bg);
        FillRect(mem_dc, &local_rect, bg_brush);
        DeleteObject(bg_brush);

        let old_font = SelectObject(mem_dc, f.ui);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        // Outline toggle button (left)
        let out_r = layout.outline_rect;
        let out_hit = TabHit::ToggleOutline;
        let out_bg = if ctx.state.pressed == out_hit {
            p.pressed_bg
        } else if ctx.show_outline {
            p.outline_active_bg
        } else if ctx.state.hover == out_hit {
            p.hover_bg
        } else {
            p.tab_strip_bg
        };
        let out_stroke = if ctx.show_outline {
            p.control_stroke
        } else {
            out_bg
        };
        fill_pill(mem_dc, out_r, out_bg, out_stroke, radius);
        let out_fg = if ctx.show_outline {
            p.accent
        } else {
            p.text_primary
        };
        SetTextColor(mem_dc, out_fg);
        if layout.compact {
            SelectObject(mem_dc, f.icon);
            let mut r = out_r;
            let gw = to_wide(GLYPH_OUTLINE);
            DrawTextW(
                mem_dc,
                gw.as_ptr(),
                -1,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            let icon_w = scale_dp(22, dpi);
            let mut icon_r = RECT {
                left: out_r.left + scale_dp(6, dpi),
                top: out_r.top,
                right: out_r.left + scale_dp(6, dpi) + icon_w,
                bottom: out_r.bottom,
            };
            SelectObject(mem_dc, f.icon);
            let gw = to_wide(GLYPH_OUTLINE);
            DrawTextW(
                mem_dc,
                gw.as_ptr(),
                -1,
                &mut icon_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            let mut lbl_r = RECT {
                left: icon_r.right + scale_dp(2, dpi),
                top: out_r.top,
                right: out_r.right - scale_dp(4, dpi),
                bottom: out_r.bottom,
            };
            SelectObject(
                mem_dc,
                if ctx.show_outline {
                    f.ui_semibold
                } else {
                    f.ui
                },
            );
            let lw = to_wide("Outline");
            DrawTextW(
                mem_dc,
                lw.as_ptr(),
                -1,
                &mut lbl_r,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Optional horizontal tab scroll buttons
        if let Some(mut sl) = layout.scroll_left_rect {
            let bg = if ctx.state.pressed == TabHit::ScrollLeft {
                p.pressed_bg
            } else if ctx.state.hover == TabHit::ScrollLeft {
                p.hover_bg
            } else {
                p.tab_strip_bg
            };
            fill_pill(mem_dc, sl, bg, bg, radius);
            SelectObject(mem_dc, f.icon_small);
            SetTextColor(mem_dc, p.text_primary);
            let gw = to_wide(GLYPH_CHEVRON_LEFT);
            DrawTextW(
                mem_dc,
                gw.as_ptr(),
                -1,
                &mut sl,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
        if let Some(mut sr) = layout.scroll_right_rect {
            let bg = if ctx.state.pressed == TabHit::ScrollRight {
                p.pressed_bg
            } else if ctx.state.hover == TabHit::ScrollRight {
                p.hover_bg
            } else {
                p.tab_strip_bg
            };
            fill_pill(mem_dc, sr, bg, bg, radius);
            SelectObject(mem_dc, f.icon_small);
            SetTextColor(mem_dc, p.text_primary);
            let gw = to_wide(GLYPH_CHEVRON_RIGHT);
            DrawTextW(
                mem_dc,
                gw.as_ptr(),
                -1,
                &mut sr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Visible tabs (strictly clipped before Copy Rich / Mode pill)
        for vt in &layout.visible_tabs {
            let Some(tab) = ctx.tabs.get(vt.index) else {
                continue;
            };
            let tr = vt.tab_rect;
            let tab_w = tr.right - tr.left;
            let is_hovered = ctx.state.hover == TabHit::SelectTab(vt.index)
                || ctx.state.hover == TabHit::CloseTab(vt.index);
            let tab_bg = if tab.active {
                p.tab_active_bg
            } else if is_hovered {
                p.hover_bg
            } else {
                p.tab_strip_bg
            };
            let tab_stroke = if tab.active { p.border } else { tab_bg };
            fill_pill(
                mem_dc,
                RECT {
                    left: tr.left,
                    top: tr.top,
                    right: tr.right,
                    bottom: tr.bottom + scale_dp(6, dpi),
                },
                tab_bg,
                tab_stroke,
                tab_radius,
            );

            // Top Fluent accent indicator bar on active tab
            if tab.active {
                let inset = scale_dp(8, dpi);
                let accent_r = RECT {
                    left: tr.left + inset,
                    top: tr.top + 1,
                    right: tr.right - inset,
                    bottom: tr.top + scale_dp(3, dpi).max(2),
                };
                if accent_r.right > accent_r.left {
                    let ab = CreateSolidBrush(p.accent);
                    FillRect(mem_dc, &accent_r, ab);
                    DeleteObject(ab);
                }
            }

            // Format badge pill (hidden on narrow tabs < 120dp per Break-UI #10)
            let mut title_left = tr.left + scale_dp(8, dpi);
            if tab_w >= badge_min_tab_w {
                let badge_w = scale_dp(34, dpi);
                let mut badge_r = RECT {
                    left: tr.left + scale_dp(6, dpi),
                    top: tr.top + scale_dp(8, dpi),
                    right: (tr.left + scale_dp(6, dpi) + badge_w)
                        .min(vt.close_rect.left - scale_dp(6, dpi)),
                    bottom: tr.bottom - scale_dp(8, dpi),
                };
                if badge_r.right > badge_r.left + scale_dp(16, dpi) {
                    fill_pill(
                        mem_dc,
                        badge_r,
                        p.callout_bg,
                        p.callout_bg,
                        scale_dp(4, dpi),
                    );
                    SelectObject(mem_dc, f.small_semibold);
                    SetTextColor(mem_dc, p.accent);
                    let bw = to_wide(tab.badge);
                    DrawTextW(
                        mem_dc,
                        bw.as_ptr(),
                        -1,
                        &mut badge_r,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    title_left = badge_r.right + scale_dp(6, dpi);
                }
            }

            // Tab title (middle-truncated) + anti-aliased 6dp dirty indicator dot
            let mut title_r = RECT {
                left: title_left,
                top: tr.top + scale_dp(2, dpi),
                right: vt.close_rect.left - scale_dp(2, dpi),
                bottom: tr.bottom - scale_dp(2, dpi),
            };
            if tab.dirty && title_r.right > title_r.left + scale_dp(12, dpi) {
                let dot_d = scale_dp(6, dpi).max(5);
                let dot_cx = title_r.left + dot_d / 2 + scale_dp(1, dpi);
                let dot_cy = (title_r.top + title_r.bottom) / 2;
                let dot_color = if tab.active { p.accent } else { p.text_muted };
                fill_circle(mem_dc, dot_cx, dot_cy, dot_d, dot_color);
                title_r.left += dot_d + scale_dp(6, dpi);
            }
            SelectObject(mem_dc, if tab.active { f.ui_semibold } else { f.ui });
            SetTextColor(
                mem_dc,
                if tab.active {
                    p.text_primary
                } else {
                    p.text_muted
                },
            );
            if title_r.right > title_r.left + scale_dp(8, dpi) {
                let approx_chars = ((title_r.right - title_r.left) / scale_dp(7, dpi).max(1))
                    .clamp(6, 48) as usize;
                let truncated = middle_truncate_filename(&tab.title, approx_chars);
                let tw = to_wide(&truncated);
                DrawTextW(
                    mem_dc,
                    tw.as_ptr(),
                    -1,
                    &mut title_r,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }

            // Close button icon (\u{E711})
            let mut cr = vt.close_rect;
            let close_hit = TabHit::CloseTab(vt.index);
            if ctx.state.pressed == close_hit || ctx.state.hover == close_hit {
                let cbg = if ctx.state.pressed == close_hit {
                    p.pressed_bg
                } else {
                    p.hover_bg
                };
                let inset = scale_dp(4, dpi);
                let pill_r = RECT {
                    left: cr.left + inset,
                    top: cr.top + inset,
                    right: cr.right - inset,
                    bottom: cr.bottom - inset,
                };
                if pill_r.right > pill_r.left {
                    fill_pill(mem_dc, pill_r, cbg, cbg, scale_dp(4, dpi));
                }
            }
            SelectObject(mem_dc, f.icon_small);
            SetTextColor(
                mem_dc,
                if ctx.state.hover == close_hit {
                    p.text_primary
                } else {
                    p.text_muted
                },
            );
            let cw = to_wide(GLYPH_CLOSE);
            DrawTextW(
                mem_dc,
                cw.as_ptr(),
                -1,
                &mut cr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // New tab '+' button (\u{E710})
        let mut add_r = layout.add_rect;
        if add_r.right > add_r.left + scale_dp(8, dpi) {
            let add_bg = if ctx.state.pressed == TabHit::NewTab {
                p.pressed_bg
            } else if ctx.state.hover == TabHit::NewTab {
                p.hover_bg
            } else {
                p.tab_strip_bg
            };
            fill_pill(mem_dc, add_r, add_bg, add_bg, radius);
            SelectObject(mem_dc, f.icon);
            SetTextColor(mem_dc, p.text_primary);
            let pw = to_wide(GLYPH_ADD);
            DrawTextW(
                mem_dc,
                pw.as_ptr(),
                -1,
                &mut add_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // 1-click Copy Rich Text button (\u{E8C8})
        let cr_r = layout.copy_rich_rect;
        if cr_r.right > cr_r.left + scale_dp(12, dpi) {
            let cr_hit = TabHit::CopyRichText;
            let cr_bg = if ctx.state.pressed == cr_hit {
                p.pressed_bg
            } else if ctx.state.hover == cr_hit {
                p.hover_bg
            } else {
                p.tab_active_bg
            };
            fill_pill(mem_dc, cr_r, cr_bg, p.control_stroke, radius);
            SetTextColor(mem_dc, p.accent);
            if layout.compact {
                SelectObject(mem_dc, f.icon);
                let mut r = cr_r;
                let gw = to_wide(GLYPH_COPY);
                DrawTextW(
                    mem_dc,
                    gw.as_ptr(),
                    -1,
                    &mut r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
            } else {
                let icon_w = scale_dp(20, dpi);
                let mut icon_r = RECT {
                    left: cr_r.left + scale_dp(6, dpi),
                    top: cr_r.top,
                    right: cr_r.left + scale_dp(6, dpi) + icon_w,
                    bottom: cr_r.bottom,
                };
                SelectObject(mem_dc, f.icon);
                let gw = to_wide(GLYPH_COPY);
                DrawTextW(
                    mem_dc,
                    gw.as_ptr(),
                    -1,
                    &mut icon_r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                let mut lbl_r = RECT {
                    left: icon_r.right + scale_dp(2, dpi),
                    top: cr_r.top,
                    right: cr_r.right - scale_dp(4, dpi),
                    bottom: cr_r.bottom,
                };
                SelectObject(mem_dc, f.ui_semibold);
                let lw = to_wide("Copy Rich");
                DrawTextW(
                    mem_dc,
                    lw.as_ptr(),
                    -1,
                    &mut lbl_r,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
            }
        }

        // Unified Fluent 2 segmented mode pill track (surface_subtle) + single elevated active thumb
        fill_pill(
            mem_dc,
            layout.pill_track_rect,
            p.surface_subtle,
            p.border,
            radius,
        );
        let thumb_inset = scale_dp(2, dpi).max(1);
        for (seg_mode, r) in layout.pill_rects {
            let selected = seg_mode == ctx.mode;
            let seg_hit = TabHit::SetMode(seg_mode);
            let thumb_r = RECT {
                left: r.left + thumb_inset,
                top: r.top + thumb_inset,
                right: r.right - thumb_inset,
                bottom: r.bottom - thumb_inset,
            };
            if selected {
                fill_pill(
                    mem_dc,
                    thumb_r,
                    p.tab_active_bg,
                    p.control_stroke,
                    scale_dp(4, dpi),
                );
            } else if ctx.state.pressed == seg_hit {
                fill_pill(
                    mem_dc,
                    thumb_r,
                    p.pressed_bg,
                    p.pressed_bg,
                    scale_dp(4, dpi),
                );
            } else if ctx.state.hover == seg_hit {
                fill_pill(mem_dc, thumb_r, p.hover_bg, p.hover_bg, scale_dp(4, dpi));
            }

            SelectObject(mem_dc, if selected { f.ui_semibold } else { f.ui });
            SetTextColor(
                mem_dc,
                if selected {
                    p.accent
                } else if ctx.state.hover == seg_hit {
                    p.text_primary
                } else {
                    p.text_muted
                },
            );
            let label = match (seg_mode, layout.compact) {
                (ReaderMode::Reader, false) => "Reader",
                (ReaderMode::Split, false) => "Split",
                (ReaderMode::Source, false) => "Source",
                (ReaderMode::Reader, true) => "Read",
                (ReaderMode::Split, true) => "Split",
                (ReaderMode::Source, true) => "Src",
            };
            let mut draw_r = thumb_r;
            let lw = to_wide(label);
            DrawTextW(
                mem_dc,
                lw.as_ptr(),
                -1,
                &mut draw_r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Bottom hairline divider
        let border_pen = CreatePen(PS_SOLID, 1, p.border);
        let old_pen = SelectObject(mem_dc, border_pen);
        MoveToEx(mem_dc, 0, h - 1, std::ptr::null_mut());
        LineTo(mem_dc, w, h - 1);
        SelectObject(mem_dc, old_pen);
        DeleteObject(border_pen);

        SelectObject(mem_dc, old_font);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
