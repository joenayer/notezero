//! Double-buffered ClearType GDI native reader for NoteZero's `Document` AST.
//! Fully DPI-scaled via `LayoutMetrics`, cached `ReaderFonts`, O(log L) binary-search prefix
//! wrapping, overflow ellipsis on code/diff/badge blocks, 18dp visual / 32dp hit checkboxes,
//! and muted centered empty-document state.

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, ExtTextOutW, FillRect, GetTextExtentPoint32W, LineTo, MoveToEx,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC,
    HFONT, PS_SOLID, SRCCOPY, TRANSPARENT,
};

use crate::win32::fluent_draw::{
    fill_and_stroke_round_rect, fill_clipped_left_accent, fill_round_rect,
};
use crate::win32::large_file::{visible_block_range, VIEWPORT_CULL_MARGIN_DP};
use crate::win32::reader_state::{split_tokens, HitRegion, LayoutCacheKey};
pub use crate::win32::reader_state::{ReaderHit, ReaderViewState};
use crate::win32::theme::{Palette, ReaderFonts};
use crate::win32::to_wide;
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::reader::{DocFormat, DocSpan, Document};
use notezero::core::security::is_safe_link;

pub(crate) struct PaintCtx<'a> {
    pub(crate) dc: HDC,
    pub(crate) palette: &'a Palette,
    pub(crate) fonts: &'a ReaderFonts,
    pub(crate) metrics: &'a LayoutMetrics,
    pub(crate) dpi: u32,
    pub(crate) find_query: &'a str,
    pub(crate) origin_x: i32,
    pub(crate) origin_y: i32,
    pub(crate) scroll_y: i32,
    pub(crate) view_w: i32,
    pub(crate) view_h: i32,
    pub(crate) hits: &'a mut Vec<HitRegion>,
    pub(crate) anchors: &'a mut Vec<(usize, i32)>,
    pub(crate) line_h: i32,
    pub(crate) is_structured_config: bool,
    pub(crate) dry_run: bool,
    pub(crate) record_anchors: bool,
}

impl<'a> PaintCtx<'a> {
    pub(crate) fn measure(&self, text: &str, font: HFONT) -> (i32, i32) {
        let w: Vec<u16> = text.encode_utf16().collect();
        if w.is_empty() {
            return (0, self.line_h);
        }
        let mut sz = SIZE { cx: 0, cy: 0 };
        unsafe {
            let old = SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut sz);
            SelectObject(self.dc, old);
        }
        (sz.cx, sz.cy.max(self.line_h))
    }

    pub(crate) fn draw_text_at(&self, x: i32, y_doc: i32, text: &str, font: HFONT, color: u32) {
        if self.dry_run {
            return;
        }
        let sy = y_doc - self.scroll_y;
        let cull = scale_dp(64, self.dpi);
        if sy + cull < 0 || sy > self.view_h + cull / 2 {
            return;
        }
        let w: Vec<u16> = text.encode_utf16().collect();
        if w.is_empty() {
            return;
        }
        unsafe {
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, color);
            ExtTextOutW(
                self.dc,
                x,
                sy,
                0,
                std::ptr::null(),
                w.as_ptr(),
                w.len() as u32,
                std::ptr::null(),
            );
            SelectObject(self.dc, old);
        }
    }

    pub(crate) fn fill_box(
        &self,
        left: i32,
        top_doc: i32,
        right: i32,
        bottom_doc: i32,
        color: u32,
    ) {
        if self.dry_run {
            return;
        }
        let st = top_doc - self.scroll_y;
        let sb = bottom_doc - self.scroll_y;
        if sb < 0 || st > self.view_h {
            return;
        }
        let r = RECT {
            left,
            top: st,
            right,
            bottom: sb,
        };
        unsafe {
            let b = CreateSolidBrush(color);
            FillRect(self.dc, &r, b);
            DeleteObject(b);
        }
    }

    pub(crate) fn draw_round_card(
        &self,
        left: i32,
        top_doc: i32,
        right: i32,
        bottom_doc: i32,
        fill: u32,
        stroke: u32,
    ) {
        if self.dry_run {
            return;
        }
        let st = top_doc - self.scroll_y;
        let sb = bottom_doc - self.scroll_y;
        if sb < 0 || st > self.view_h {
            return;
        }
        let rad = scale_dp(6, self.dpi);
        let r = RECT {
            left,
            top: st,
            right,
            bottom: sb,
        };
        if fill == stroke {
            fill_round_rect(self.dc, r, fill, rad);
        } else {
            fill_and_stroke_round_rect(self.dc, r, fill, stroke, rad);
        }
    }

    pub(crate) fn draw_clipped_left_accent(
        &self,
        left: i32,
        top_doc: i32,
        right: i32,
        bottom_doc: i32,
        accent_w: i32,
        accent: u32,
    ) {
        if self.dry_run {
            return;
        }
        let st = top_doc - self.scroll_y;
        let sb = bottom_doc - self.scroll_y;
        if sb < 0 || st > self.view_h {
            return;
        }
        let rad = scale_dp(6, self.dpi);
        let card = RECT {
            left,
            top: st,
            right,
            bottom: sb,
        };
        fill_clipped_left_accent(self.dc, card, rad, accent_w, accent);
    }

    pub(crate) fn push_hit(
        &mut self,
        left: i32,
        top_doc: i32,
        right: i32,
        bottom_doc: i32,
        target: ReaderHit,
    ) {
        if self.dry_run {
            return;
        }
        let st = top_doc - self.scroll_y;
        let sb = bottom_doc - self.scroll_y;
        if sb < 0 || st > self.view_h {
            return;
        }
        self.hits.push(HitRegion {
            rect: RECT {
                left: self.origin_x + left,
                top: self.origin_y + st,
                right: self.origin_x + right,
                bottom: self.origin_y + sb,
            },
            target,
        });
    }

    /// Truncates `text` to fit within `max_px`, appending `…` if overflowed (Break-UI #4 & #5).
    pub(crate) fn clip_with_ellipsis(&self, text: &str, font: HFONT, max_px: i32) -> String {
        let (full_w, _) = self.measure(text, font);
        if full_w <= max_px {
            return text.to_owned();
        }
        let (ell_w, _) = self.measure("…", font);
        let budget = (max_px - ell_w).max(scale_dp(12, self.dpi));
        let prefix = fit_prefix_chars(self, text, font, budget);
        format!("{prefix}…")
    }

    /// Renders wrapped spans inside `[left, left + max_w]` with O(log L) char-boundary fallback
    /// and Find-in-page highlight pills. Returns the new `y_doc`.
    pub(crate) fn render_spans(
        &mut self,
        spans: &[DocSpan],
        left: i32,
        mut y_doc: i32,
        max_w: i32,
        override_font: Option<HFONT>,
        base_color: u32,
    ) -> i32 {
        let max_w = max_w.max(scale_dp(60, self.dpi));
        let mut x = left;
        let mut row_h = self.line_h;
        let query_lower = self.find_query.to_ascii_lowercase();
        let line_gap = scale_dp(2, self.dpi);
        let code_pad = scale_dp(6, self.dpi);

        for span in spans {
            let font = override_font.unwrap_or_else(|| self.fonts.for_span(span));
            let color = if span.style.link.is_some() && span.style.link_safe {
                self.palette.accent
            } else {
                base_color
            };

            for part in split_tokens(&span.text) {
                if part == "\n" {
                    x = left;
                    y_doc += row_h + line_gap;
                    continue;
                }
                let pad = if span.style.code { code_pad } else { 0 };
                let mut slice = part;
                while !slice.is_empty() {
                    let (tw, th) = self.measure(slice, font);
                    row_h = row_h.max(th);
                    if x > left && x + tw + pad > left + max_w {
                        x = left;
                        y_doc += row_h + line_gap;
                    }
                    let avail = (left + max_w - x - pad).max(scale_dp(24, self.dpi));
                    let chunk = if tw > avail {
                        fit_prefix_chars(self, slice, font, avail)
                    } else {
                        slice
                    };
                    let (cw, ch) = self.measure(chunk, font);
                    row_h = row_h.max(ch);

                    if !query_lower.is_empty() && chunk.to_ascii_lowercase().contains(&query_lower)
                    {
                        self.fill_box(
                            x,
                            y_doc,
                            x + cw + pad,
                            y_doc + ch,
                            self.palette.find_highlight_bg,
                        );
                    } else if span.style.code {
                        self.fill_box(x, y_doc, x + cw + pad, y_doc + ch, self.palette.code_bg);
                    }

                    self.draw_text_at(x + pad / 2, y_doc, chunk, font, color);

                    if let Some(ref url) = span.style.link {
                        if span.style.link_safe && is_safe_link(url) {
                            self.push_hit(
                                x,
                                y_doc,
                                x + cw + pad,
                                y_doc + ch,
                                ReaderHit::Link(url.clone()),
                            );
                        }
                    }

                    x += cw + pad;
                    slice = &slice[chunk.len()..];
                    if !slice.is_empty() {
                        x = left;
                        y_doc += row_h + line_gap;
                    }
                }
            }
        }
        y_doc + row_h + scale_dp(4, self.dpi)
    }
}

pub struct ReaderPaintOpts<'a> {
    pub doc_gen: u64,
    pub zoom_percent: i32,
    pub find_query: &'a str,
    pub loading_label: Option<&'a str>,
    pub fonts: &'a ReaderFonts,
    pub metrics: &'a LayoutMetrics,
}

/// Paints the full `Document` into `rect` using double-buffered ClearType GDI.
pub fn paint_reader_view(
    hdc: HDC,
    rect: RECT,
    doc: &Document,
    state: &mut ReaderViewState,
    palette: &Palette,
    opts: &ReaderPaintOpts<'_>,
) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let dpi = opts.metrics.dpi;
    let local_rect = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    state.hits.clear();

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg_brush = CreateSolidBrush(palette.window_bg);
        FillRect(mem_dc, &local_rect, bg_brush);
        DeleteObject(bg_brush);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let side_pad = opts.metrics.reader_side_pad;
        let min_col = opts.metrics.reader_min_col_w;
        let max_col = opts.metrics.reader_max_col_w;
        let col_w = if w >= min_col + side_pad * 2 {
            (w - side_pad * 2).clamp(min_col, max_col)
        } else {
            (w - scale_dp(16, dpi)).max(scale_dp(120, dpi))
        };
        let col_left = ((w - col_w) / 2).max(scale_dp(8, dpi));
        let dpi_scale = (dpi.clamp(72, 384) as f32) / 96.0;
        let base_line_h = ((22.0 * (opts.zoom_percent.clamp(25, 500) as f32 / 100.0) * dpi_scale)
            .round() as i32)
            .max(scale_dp(14, dpi));

        if doc.blocks.is_empty() {
            state.anchors.clear();
            state.invalidate_layout();
            if let Some(loading_text) = opts.loading_label {
                // Calm Fluent 2 loading state: never flash "Empty document" while a file is loading.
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
                let widths = [88, 96, 72];
                for (idx, pct) in widths.iter().enumerate() {
                    let ly = skel_top
                        + title_h
                        + scale_dp(18, dpi)
                        + (idx as i32) * (line_h_sk + line_gap);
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
                let lbl_top = skel_top
                    + title_h
                    + scale_dp(18, dpi)
                    + 3 * (line_h_sk + line_gap)
                    + scale_dp(12, dpi);
                let mut lbl_r = RECT {
                    left: col_left,
                    top: lbl_top,
                    right: col_left + col_w,
                    bottom: lbl_top + base_line_h,
                };
                let old_f = SelectObject(mem_dc, opts.fonts.small);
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
                // Break-UI #15: Muted centered empty-state message for 0-byte files
                let mut empty_r = RECT {
                    left: col_left,
                    top: (h / 3).max(scale_dp(24, dpi)),
                    right: col_left + col_w,
                    bottom: (h / 3).max(scale_dp(24, dpi)) + base_line_h * 2,
                };
                let old_f = SelectObject(mem_dc, opts.fonts.body);
                SetTextColor(mem_dc, palette.text_muted);
                let msg =
                    to_wide("Empty document — switch to Source or Split view to start writing");
                DrawTextW(
                    mem_dc,
                    msg.as_ptr(),
                    -1,
                    &mut empty_r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                SelectObject(mem_dc, old_f);
            }
            state.content_height = h;
        } else {
            let cache_key = LayoutCacheKey {
                doc_gen: opts.doc_gen,
                col_w,
                zoom_percent: opts.zoom_percent,
                dpi,
                block_count: doc.blocks.len(),
            };
            let cache_hit = state.layout_key == cache_key
                && state.block_tops.len() == doc.blocks.len()
                && state.block_bottoms.len() == doc.blocks.len();

            if !cache_hit {
                state.anchors.clear();
                state.block_tops.clear();
                state.block_bottoms.clear();
                state.block_tops.reserve(doc.blocks.len());
                state.block_bottoms.reserve(doc.blocks.len());
            }
            let mut ctx = PaintCtx {
                dc: mem_dc,
                palette,
                fonts: opts.fonts,
                metrics: opts.metrics,
                dpi,
                find_query: opts.find_query,
                origin_x: rect.left,
                origin_y: rect.top,
                scroll_y: state.scroll_y,
                view_w: w,
                view_h: h,
                hits: &mut state.hits,
                anchors: &mut state.anchors,
                line_h: base_line_h,
                is_structured_config: matches!(
                    doc.format,
                    DocFormat::Json | DocFormat::Yaml | DocFormat::Toml
                ),
                dry_run: false,
                record_anchors: !cache_hit,
            };
            let diff_spans = crate::win32::reader_blocks::compute_diff_inline_spans(&doc.blocks);
            let span_at = |i: usize| diff_spans.get(i..i + 1).unwrap_or(&[]);
            let cull_margin = scale_dp(VIEWPORT_CULL_MARGIN_DP, dpi);
            if cache_hit {
                for idx in visible_block_range(
                    &state.block_tops,
                    &state.block_bottoms,
                    state.scroll_y,
                    h,
                    cull_margin,
                ) {
                    let _ = ctx.render_blocks_with_diff(
                        &doc.blocks[idx..idx + 1],
                        span_at(idx),
                        col_left,
                        state.block_tops[idx],
                        col_w,
                    );
                }
            } else {
                let mut y = scale_dp(20, dpi);
                for (idx, block) in doc.blocks.iter().enumerate() {
                    state.block_tops.push(y);
                    y = ctx.render_blocks_with_diff(
                        std::slice::from_ref(block),
                        span_at(idx),
                        col_left,
                        y,
                        col_w,
                    );
                    state.block_bottoms.push(y);
                }
                state.content_height = y + scale_dp(32, dpi);
                state.layout_key = cache_key;
                if let Some(blk) = state.pending_scroll_block.take() {
                    if let Some(&top_y) = state.block_tops.get(blk) {
                        let new_scroll = (top_y - 24).clamp(0, (state.content_height - h).max(0));
                        if new_scroll != state.scroll_y {
                            state.scroll_y = new_scroll;
                            ctx.scroll_y = new_scroll;
                            ctx.hits.clear();
                            ctx.record_anchors = false;
                            let bg2 = CreateSolidBrush(palette.window_bg);
                            FillRect(mem_dc, &local_rect, bg2);
                            DeleteObject(bg2);
                            for idx in visible_block_range(
                                &state.block_tops,
                                &state.block_bottoms,
                                state.scroll_y,
                                h,
                                cull_margin,
                            ) {
                                let _ = ctx.render_blocks_with_diff(
                                    &doc.blocks[idx..idx + 1],
                                    span_at(idx),
                                    col_left,
                                    state.block_tops[idx],
                                    col_w,
                                );
                            }
                        }
                    }
                }
            }
        }

        // Interactive Windows 11 Fluent 2 overlay scrollbar (3dp idle -> 6dp hovered/dragged)
        state.paint_overlay_scrollbar(mem_dc, rect, w, h, dpi, palette);

        // Left border separator when in Split view
        if rect.left > 0 {
            let pen = CreatePen(PS_SOLID, 1, palette.border);
            let old_p = SelectObject(mem_dc, pen);
            MoveToEx(mem_dc, 0, 0, std::ptr::null_mut());
            LineTo(mem_dc, 0, h);
            SelectObject(mem_dc, old_p);
            DeleteObject(pen);
        }

        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}

/// O(log L) binary-search prefix fit on UTF-8 char boundaries (Break-UI #14).
pub(crate) fn fit_prefix_chars<'a>(
    ctx: &PaintCtx<'_>,
    text: &'a str,
    font: HFONT,
    max_px: i32,
) -> &'a str {
    if text.is_empty() || ctx.measure(text, font).0 <= max_px {
        return text;
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
    let (mut lo, mut hi, mut best) = (0usize, ends.len(), 1usize);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if ctx.measure(&text[..ends[mid]], font).0 <= max_px {
            best = mid + 1;
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    &text[..ends[best.saturating_sub(1).min(ends.len() - 1)]]
}
