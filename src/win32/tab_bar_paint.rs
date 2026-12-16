//! Double-buffered ClearType owner-draw painting for the Windows 11 Fluent 2 tab strip.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, LineTo, MoveToEx, SelectObject, SetBkMode, SetTextColor,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, PS_SOLID,
    SRCCOPY, TRANSPARENT,
};

use crate::win32::fluent_draw::{fill_and_stroke_round_rect, fill_circle, fill_round_rect};
use crate::win32::tab_bar::{compute_layout, TabBarState, TabHit, TabSummary};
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

            // Format badge pill (hidden on narrow tabs < 120dp per Break-UI #10; width measured to text)
            let mut title_left = tr.left + scale_dp(8, dpi);
            if tab_w >= badge_min_tab_w {
                SelectObject(mem_dc, f.small_semibold);
                let bw = to_wide(tab.badge);
                let mut bsz = windows_sys::Win32::Foundation::SIZE { cx: 0, cy: 0 };
                let bw_len = bw.len().saturating_sub(1) as i32;
                if bw_len > 0 {
                    windows_sys::Win32::Graphics::Gdi::GetTextExtentPoint32W(
                        mem_dc,
                        bw.as_ptr(),
                        bw_len,
                        &mut bsz,
                    );
                }
                let badge_w = (bsz.cx + scale_dp(12, dpi)).max(scale_dp(22, dpi));
                let badge_h = scale_dp(18, dpi)
                    .min((tr.bottom - tr.top - scale_dp(8, dpi)).max(scale_dp(14, dpi)));
                let badge_top = tr.top + ((tr.bottom - tr.top) - badge_h) / 2;
                let mut badge_r = RECT {
                    left: tr.left + scale_dp(8, dpi),
                    top: badge_top,
                    right: (tr.left + scale_dp(8, dpi) + badge_w)
                        .min(vt.close_rect.left - scale_dp(6, dpi)),
                    bottom: badge_top + badge_h,
                };
                if badge_r.right > badge_r.left + scale_dp(16, dpi) {
                    fill_pill(
                        mem_dc,
                        badge_r,
                        p.callout_bg,
                        p.callout_bg,
                        scale_dp(4, dpi),
                    );
                    SetTextColor(mem_dc, p.accent);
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

        // Bottom hairline divider — split around active tab so it merges cleanly into command bar
        let active_span = layout.visible_tabs.iter().find_map(|vt| {
            ctx.tabs
                .get(vt.index)
                .filter(|t| t.active)
                .map(|_| (vt.tab_rect.left + 1, vt.tab_rect.right - 1))
        });
        let border_pen = CreatePen(PS_SOLID, 1, p.border);
        let old_pen = SelectObject(mem_dc, border_pen);
        if let Some((al, ar)) = active_span {
            if al > 0 {
                MoveToEx(mem_dc, 0, h - 1, std::ptr::null_mut());
                LineTo(mem_dc, al, h - 1);
            }
            if ar < w {
                MoveToEx(mem_dc, ar, h - 1, std::ptr::null_mut());
                LineTo(mem_dc, w, h - 1);
            }
        } else {
            MoveToEx(mem_dc, 0, h - 1, std::ptr::null_mut());
            LineTo(mem_dc, w, h - 1);
        }
        SelectObject(mem_dc, old_pen);
        DeleteObject(border_pen);

        SelectObject(mem_dc, old_font);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
