//! Scroll, anchor, hit-region state, and token splitting for `reader_view`.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, SelectObject, SetTextColor, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC,
};

use crate::win32::fluent_draw::fill_round_rect;
use crate::win32::theme::{Palette, ReaderFonts};
use crate::win32::to_wide;
use notezero::core::design_tokens::scale_dp;
use notezero::core::reader::OutlineEntry;
use notezero::core::reader_cache::IncrementalReaderCache;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarHit {
    #[default]
    None,
    Thumb,
    Track,
}

#[derive(Debug, Clone)]
pub enum ReaderHit {
    Link(String),
    TaskCheckbox(usize),
    CopyCode { code: String, lang: String },
    SecretPill { id: usize, raw: String },
}

#[derive(Clone)]
pub(crate) struct HitRegion {
    pub(crate) rect: RECT,
    pub(crate) target: ReaderHit,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LayoutCacheKey {
    pub(crate) doc_gen: u64,
    pub(crate) col_w: i32,
    pub(crate) zoom_percent: i32,
    pub(crate) dpi: u32,
    pub(crate) block_count: usize,
}

#[derive(Default)]
pub struct ReaderViewState {
    pub scroll_y: i32,
    pub content_height: i32,
    pub anchors: Vec<(usize, i32)>,
    pub(crate) hits: Vec<HitRegion>,
    pub(crate) layout_key: LayoutCacheKey,
    pub(crate) block_tops: Vec<i32>,
    pub(crate) block_bottoms: Vec<i32>,
    pub scrollbar_hovered: bool,
    pub scrollbar_dragging: bool,
    pub scrollbar_drag_offset: i32,
    pub(crate) scrollbar_track: Option<RECT>,
    pub(crate) scrollbar_thumb: Option<RECT>,
    pub(crate) pending_scroll_block: Option<usize>,
    pub(crate) last_find_query: String,
    pub(crate) last_find_idx: Option<usize>,
    pub(crate) ast_cache: IncrementalReaderCache,
    pub(crate) revealed_secrets: Vec<usize>,
    pub(crate) unmask_secrets: bool,
    pub(crate) image_cache: crate::win32::reader_image::ReaderImageCache,
}

impl ReaderViewState {
    pub fn invalidate_layout(&mut self) {
        self.block_tops.clear();
        self.block_bottoms.clear();
        self.layout_key = LayoutCacheKey::default();
    }
    pub fn scroll_by(&mut self, delta: i32, viewport_h: i32) {
        let max_scroll = (self.content_height - viewport_h).max(0);
        self.scroll_y = (self.scroll_y + delta).clamp(0, max_scroll);
    }

    pub fn clamp_scroll(&mut self, viewport_h: i32) {
        let max_scroll = (self.content_height - viewport_h).max(0);
        self.scroll_y = self.scroll_y.clamp(0, max_scroll);
    }

    /// Scrolls the Reader View directly to the rendered y-offset for `source_line`.
    pub fn scroll_to_source_line(&mut self, source_line: usize, viewport_h: i32) {
        if let Some((_, y_doc)) = self
            .anchors
            .iter()
            .find(|(ln, _)| *ln == source_line)
            .or_else(|| self.anchors.iter().rev().find(|(ln, _)| *ln <= source_line))
        {
            let max_scroll = (self.content_height - viewport_h).max(0);
            self.scroll_y = (*y_doc - 16).clamp(0, max_scroll);
        }
    }

    /// Returns the `source_line` of the currently visible outline section at `scroll_y`.
    pub fn active_outline_line(&self, entries: &[OutlineEntry]) -> usize {
        let threshold = self.scroll_y + 44;
        let mut active = entries.first().map_or(1, |e| e.source_line);
        for entry in entries {
            if let Some((_, y_doc)) = self.anchors.iter().find(|(ln, _)| *ln == entry.source_line) {
                if *y_doc <= threshold {
                    active = entry.source_line;
                }
            }
        }
        active
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<ReaderHit> {
        for h in &self.hits {
            if x >= h.rect.left && x < h.rect.right && y >= h.rect.top && y < h.rect.bottom {
                return Some(h.target.clone());
            }
        }
        None
    }

    pub fn hit_test_scrollbar(&self, x: i32, y: i32) -> ScrollbarHit {
        if let Some(t) = self.scrollbar_thumb {
            if x >= t.left && x < t.right && y >= t.top && y < t.bottom {
                return ScrollbarHit::Thumb;
            }
        }
        if let Some(tr) = self.scrollbar_track {
            if x >= tr.left && x < tr.right && y >= tr.top && y < tr.bottom {
                return ScrollbarHit::Track;
            }
        }
        ScrollbarHit::None
    }

    pub fn thumb_top(&self) -> Option<i32> {
        self.scrollbar_thumb.map(|r| r.top)
    }

    pub fn thumb_height(&self) -> i32 {
        self.scrollbar_thumb
            .map_or(24, |r| (r.bottom - r.top).max(1))
    }

    pub fn scroll_to_thumb_top(&mut self, desired_thumb_top: i32, viewport_h: i32) {
        let (Some(track), Some(thumb)) = (self.scrollbar_track, self.scrollbar_thumb) else {
            return;
        };
        let track_h = (track.bottom - track.top).max(1);
        let thumb_h = (thumb.bottom - thumb.top).clamp(1, track_h);
        let travel = (track_h - thumb_h).max(1);
        let rel = (desired_thumb_top - track.top).clamp(0, travel);
        let max_scroll = (self.content_height - viewport_h).max(0);
        self.scroll_y = ((rel as f32 / travel as f32) * max_scroll as f32).round() as i32;
        self.clamp_scroll(viewport_h);
    }

    /// Paints the Fluent 2 overlay scrollbar (3dp idle -> 6dp hovered/dragged) and updates
    /// track/thumb hit rects.
    pub(crate) fn paint_overlay_scrollbar(
        &mut self,
        mem_dc: HDC,
        rect: RECT,
        w: i32,
        h: i32,
        dpi: u32,
        palette: &Palette,
    ) {
        if self.content_height <= h {
            self.scrollbar_track = None;
            self.scrollbar_thumb = None;
            return;
        }
        let track_pad = scale_dp(4, dpi);
        let track_h = (h - track_pad * 2).max(1);
        let min_thumb = scale_dp(24, dpi) as f32;
        let thumb_h = ((h as f32 / self.content_height as f32) * track_h as f32)
            .round()
            .max(min_thumb)
            .min(track_h as f32) as i32;
        let max_s = (self.content_height - h).max(1);
        let thumb_y =
            track_pad + ((self.scroll_y as f32 / max_s as f32) * (track_h - thumb_h) as f32) as i32;
        let expanded = self.scrollbar_hovered || self.scrollbar_dragging;
        let sb_w = if expanded {
            scale_dp(6, dpi).max(5)
        } else {
            scale_dp(3, dpi).max(2)
        };
        let right_inset = scale_dp(2, dpi);
        let sb_r = RECT {
            left: w - right_inset - sb_w,
            top: thumb_y,
            right: w - right_inset,
            bottom: thumb_y + thumb_h,
        };
        let sb_color = if self.scrollbar_dragging {
            palette.accent
        } else if self.scrollbar_hovered {
            palette.text_muted
        } else {
            palette.control_stroke
        };
        fill_round_rect(mem_dc, sb_r, sb_color, (sb_w / 2).max(1));

        let hit_w = scale_dp(14, dpi).max(12);
        self.scrollbar_track = Some(RECT {
            left: rect.right - hit_w,
            top: rect.top + track_pad,
            right: rect.right,
            bottom: rect.bottom - track_pad,
        });
        self.scrollbar_thumb = Some(RECT {
            left: rect.right - hit_w,
            top: rect.top + thumb_y,
            right: rect.right,
            bottom: rect.top + thumb_y + thumb_h,
        });
    }
}

pub(crate) fn split_tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if i > start {
                out.push(&text[start..i]);
            }
            out.push("\n");
            i += 1;
            start = i;
        } else if bytes[i] == b' ' {
            let end = i + 1;
            out.push(&text[start..end]);
            i = end;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < bytes.len() {
        out.push(&text[start..]);
    }
    out
}

/// Geometry inputs for `paint_empty_reader_state`.
pub(crate) struct EmptyReaderLayout {
    pub(crate) col_left: i32,
    pub(crate) col_w: i32,
    pub(crate) h: i32,
    pub(crate) base_line_h: i32,
    pub(crate) dpi: u32,
}

/// Paints the calm Fluent 2 skeleton loading state or centered 0-byte empty state.
pub(crate) unsafe fn paint_empty_reader_state(
    mem_dc: HDC,
    lay: EmptyReaderLayout,
    palette: &Palette,
    fonts: &ReaderFonts,
    loading_label: Option<&str>,
) {
    let EmptyReaderLayout {
        col_left,
        col_w,
        h,
        base_line_h,
        dpi,
    } = lay;
    if let Some(loading_text) = loading_label {
        let skel_top = (h / 4).max(scale_dp(36, dpi));
        let radius = scale_dp(4, dpi).max(2);
        let title_w = (col_w * 42 / 100).max(scale_dp(120, dpi));
        let title_h = scale_dp(18, dpi);
        fill_round_rect(
            mem_dc,
            RECT {
                left: col_left,
                top: skel_top,
                right: col_left + title_w,
                bottom: skel_top + title_h,
            },
            palette.surface_bg,
            radius,
        );
        let line_h_sk = scale_dp(11, dpi);
        let line_gap = scale_dp(10, dpi);
        for (idx, pct) in [88, 96, 72].iter().enumerate() {
            let ly = skel_top + title_h + scale_dp(18, dpi) + (idx as i32) * (line_h_sk + line_gap);
            let lw = (col_w * pct / 100).max(scale_dp(80, dpi));
            fill_round_rect(
                mem_dc,
                RECT {
                    left: col_left,
                    top: ly,
                    right: col_left + lw,
                    bottom: ly + line_h_sk,
                },
                palette.surface_bg,
                radius,
            );
        }
        let lbl_top =
            skel_top + title_h + scale_dp(18, dpi) + 3 * (line_h_sk + line_gap) + scale_dp(12, dpi);
        let mut lbl_r = RECT {
            left: col_left,
            top: lbl_top,
            right: col_left + col_w,
            bottom: lbl_top + base_line_h,
        };
        let old_f = SelectObject(mem_dc, fonts.small);
        SetTextColor(mem_dc, palette.text_muted);
        let msg = to_wide(loading_text);
        DrawTextW(
            mem_dc,
            msg.as_ptr(),
            -1,
            &mut lbl_r,
            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(mem_dc, old_f);
    } else {
        let mut empty_r = RECT {
            left: col_left,
            top: (h / 3).max(scale_dp(24, dpi)),
            right: col_left + col_w,
            bottom: (h / 3).max(scale_dp(24, dpi)) + base_line_h * 2,
        };
        let old_f = SelectObject(mem_dc, fonts.body);
        SetTextColor(mem_dc, palette.text_muted);
        let msg = to_wide("Empty document — switch to Source or Split view to start writing");
        DrawTextW(
            mem_dc,
            msg.as_ptr(),
            -1,
            &mut empty_r,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(mem_dc, old_f);
    }
}

impl<'a> super::reader_view::PaintCtx<'a> {
    pub(crate) fn render_frontmatter(
        &mut self,
        entries: &[(String, String)],
        left: i32,
        mut y: i32,
        max_w: i32,
    ) -> i32 {
        let dpi = self.dpi;
        let (pills, extra) = notezero::core::wikilinks::split_frontmatter_pills(entries);
        if !pills.is_empty() {
            let pad_x = scale_dp(8, dpi);
            let pad_y = scale_dp(3, dpi);
            let gap = scale_dp(6, dpi);
            let mut cx = left;
            let mut row_h = scale_dp(20, dpi);
            for (label, is_tag) in &pills {
                let clipped = self.clip_with_ellipsis(
                    label,
                    self.fonts.small,
                    (max_w - pad_x * 2).max(scale_dp(40, dpi)),
                );
                let (tw, th) = self.measure(&clipped, self.fonts.small);
                let (pw, ph) = (tw + pad_x * 2, th + pad_y * 2);
                if cx > left && cx + pw > left + max_w {
                    cx = left;
                    y += row_h + gap;
                }
                row_h = row_h.max(ph);
                let fg = if *is_tag {
                    self.palette.accent
                } else {
                    self.palette.text_muted
                };
                self.draw_round_card(
                    cx,
                    y,
                    cx + pw,
                    y + ph,
                    self.palette.surface_bg,
                    self.palette.border,
                );
                self.draw_text_at(cx + pad_x, y + pad_y, &clipped, self.fonts.small, fg);
                cx += pw + gap;
            }
            y += row_h + scale_dp(10, dpi);
        }
        if !extra.is_empty() {
            let headers = vec![
                vec![notezero::core::reader::DocSpan::plain("Property")],
                vec![notezero::core::reader::DocSpan::plain("Value")],
            ];
            let rows: Vec<Vec<Vec<notezero::core::reader::DocSpan>>> = extra
                .into_iter()
                .map(|(k, v)| {
                    vec![
                        vec![notezero::core::reader::DocSpan::plain(k)],
                        vec![notezero::core::reader::DocSpan::plain(v)],
                    ]
                })
                .collect();
            y = self.render_table(
                &headers,
                &[
                    notezero::core::reader::Align::Left,
                    notezero::core::reader::Align::Left,
                ],
                &rows,
                left,
                y,
                max_w,
            ) + scale_dp(10, dpi);
        }
        y
    }
}
