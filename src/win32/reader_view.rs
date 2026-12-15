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
use notezero::core::reader::{
    AlertKind, Align, DiffLineKind, DocBlock, DocFormat, DocSpan, Document,
};
use notezero::core::security::is_safe_link;

const GLYPH_CHECKMARK: &str = "\u{E73E}";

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

    fn push_hit(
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
    fn clip_with_ellipsis(&self, text: &str, font: HFONT, max_px: i32) -> String {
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
    fn render_spans(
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

    fn render_blocks(&mut self, blocks: &[DocBlock], left: i32, mut y: i32, max_w: i32) -> i32 {
        let dpi = self.dpi;
        for block in blocks {
            match block {
                DocBlock::Heading {
                    level,
                    source_line,
                    spans,
                } => {
                    let font = self.fonts.for_heading(*level);
                    y += scale_dp(if *level <= 2 { 10 } else { 6 }, dpi);
                    if !self.dry_run && self.record_anchors {
                        self.anchors.push((*source_line, y));
                    }
                    y = self.render_spans(
                        spans,
                        left,
                        y,
                        max_w,
                        Some(font),
                        self.palette.text_primary,
                    );
                    if *level <= 2 {
                        self.fill_box(left, y, left + max_w, y + 1, self.palette.border);
                        y += scale_dp(8, dpi);
                    } else {
                        y += scale_dp(4, dpi);
                    }
                }
                DocBlock::Paragraph { spans, .. } => {
                    y = self.render_spans(spans, left, y, max_w, None, self.palette.text_primary);
                    y += scale_dp(8, dpi);
                }
                DocBlock::CodeBlock { lang, code, .. } => {
                    let top = y;
                    let header_h = scale_dp(if lang.is_empty() { 8 } else { 24 }, dpi);
                    let code_lines: Vec<&str> = code.lines().collect();
                    let line_count = code_lines.len().max(1) as i32;
                    let code_h = (self.line_h - scale_dp(1, dpi)).max(scale_dp(15, dpi));
                    let box_h = header_h + line_count * code_h + scale_dp(14, dpi);
                    let pad = scale_dp(12, dpi);
                    self.draw_round_card(
                        left,
                        top,
                        left + max_w,
                        top + box_h,
                        self.palette.code_bg,
                        self.palette.border,
                    );
                    if !lang.is_empty() {
                        self.draw_text_at(
                            left + pad,
                            top + scale_dp(5, dpi),
                            lang,
                            self.fonts.small,
                            self.palette.text_muted,
                        );
                    }
                    let mut cy = top + header_h + scale_dp(4, dpi);
                    let code_w = (max_w - pad * 2).max(scale_dp(40, dpi));
                    for (lidx, line) in code_lines.iter().enumerate() {
                        if self.is_structured_config && !self.dry_run && self.record_anchors {
                            self.anchors.push((lidx + 1, cy));
                        }
                        let clipped = self.clip_with_ellipsis(line, self.fonts.code, code_w);
                        self.draw_text_at(
                            left + pad,
                            cy,
                            &clipped,
                            self.fonts.code,
                            self.palette.text_primary,
                        );
                        cy += code_h;
                    }
                    y = top + box_h + scale_dp(10, dpi);
                }
                DocBlock::BlockQuote { blocks: inner, .. } => {
                    let top = y;
                    let indent = scale_dp(18, dpi);
                    let end_y = self.render_blocks(
                        inner,
                        left + indent,
                        y + scale_dp(2, dpi),
                        (max_w - indent).max(scale_dp(80, dpi)),
                    );
                    self.fill_box(
                        left + scale_dp(4, dpi),
                        top,
                        left + scale_dp(8, dpi),
                        end_y - scale_dp(4, dpi),
                        self.palette.border,
                    );
                    y = end_y + scale_dp(4, dpi);
                }
                DocBlock::Alert {
                    kind,
                    blocks: inner,
                    ..
                } => {
                    let accent = match kind {
                        AlertKind::Note => self.palette.alert_note,
                        AlertKind::Tip => self.palette.alert_tip,
                        AlertKind::Important => self.palette.alert_important,
                        AlertKind::Warning => self.palette.alert_warning,
                        AlertKind::Caution => self.palette.alert_caution,
                    };
                    let top = y;
                    let pad = scale_dp(16, dpi);
                    let inner_top = top + self.line_h + scale_dp(12, dpi);
                    let inner_w = (max_w - scale_dp(26, dpi)).max(scale_dp(80, dpi));
                    let was_dry = self.dry_run;
                    self.dry_run = true;
                    let measured_end = self.render_blocks(inner, left + pad, inner_top, inner_w);
                    self.dry_run = was_dry;
                    let card_bottom = (measured_end + scale_dp(6, dpi))
                        .max(inner_top + self.line_h + scale_dp(8, dpi));
                    self.draw_round_card(
                        left,
                        top,
                        left + max_w,
                        card_bottom,
                        self.palette.callout_bg,
                        self.palette.border,
                    );
                    self.draw_clipped_left_accent(
                        left,
                        top,
                        left + max_w,
                        card_bottom,
                        scale_dp(4, dpi),
                        accent,
                    );
                    self.draw_text_at(
                        left + pad,
                        top + scale_dp(8, dpi),
                        kind.label(),
                        self.fonts.bold,
                        accent,
                    );
                    let _ = self.render_blocks(inner, left + pad, inner_top, inner_w);
                    y = card_bottom + scale_dp(10, dpi);
                }
                DocBlock::List { items } => {
                    let indent_step = scale_dp(18, dpi);
                    let cb_vis = self.metrics.checkbox_visual;
                    let cb_hit = self.metrics.checkbox_hit;
                    let text_off = (cb_vis + scale_dp(8, dpi)).max(scale_dp(24, dpi));
                    for item in items {
                        let indent = i32::from(item.depth.min(6)) * indent_step;
                        let ix = left + indent;
                        if let Some(checked) = item.task {
                            let box_top = y + ((self.line_h - cb_vis) / 2).max(1);
                            let fill = if checked {
                                self.palette.accent
                            } else {
                                self.palette.window_bg
                            };
                            let stroke = if checked {
                                self.palette.accent
                            } else {
                                self.palette.control_stroke
                            };
                            self.draw_round_card(
                                ix,
                                box_top,
                                ix + cb_vis,
                                box_top + cb_vis,
                                fill,
                                stroke,
                            );
                            if checked && !self.dry_run {
                                let sy = box_top - self.scroll_y;
                                if sy + cb_vis >= 0 && sy <= self.view_h {
                                    let mut cr = RECT {
                                        left: ix,
                                        top: sy,
                                        right: ix + cb_vis,
                                        bottom: sy + cb_vis,
                                    };
                                    let gw = to_wide(GLYPH_CHECKMARK);
                                    unsafe {
                                        let old_f = SelectObject(self.dc, self.fonts.icon);
                                        SetTextColor(self.dc, self.palette.accent_fg);
                                        DrawTextW(
                                            self.dc,
                                            gw.as_ptr(),
                                            -1,
                                            &mut cr,
                                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                                        );
                                        SelectObject(self.dc, old_f);
                                    }
                                }
                            }
                            let hit_pad = ((cb_hit - cb_vis) / 2).max(2);
                            self.push_hit(
                                ix - hit_pad,
                                box_top - hit_pad,
                                ix + cb_vis + hit_pad,
                                box_top + cb_vis + hit_pad,
                                ReaderHit::TaskCheckbox(item.source_line),
                            );
                        } else {
                            let marker = if item.ordered {
                                format!("{}.", item.index)
                            } else {
                                "•".to_owned()
                            };
                            self.draw_text_at(
                                ix + scale_dp(2, dpi),
                                y,
                                &marker,
                                self.fonts.bold,
                                self.palette.text_muted,
                            );
                        }
                        let item_color = if item.task == Some(true) {
                            self.palette.text_muted
                        } else {
                            self.palette.text_primary
                        };
                        y = self.render_spans(
                            &item.spans,
                            ix + text_off,
                            y,
                            (max_w - indent - text_off).max(scale_dp(80, dpi)),
                            None,
                            item_color,
                        );
                    }
                    y += scale_dp(8, dpi);
                }
                DocBlock::Table {
                    headers,
                    alignments,
                    rows,
                    ..
                } => {
                    let (tbl_left, tbl_max_w) = if headers.len() >= 5 {
                        let side_pad = self.metrics.reader_side_pad;
                        let wide_w = (self.view_w - side_pad * 2).max(max_w);
                        let wide_left =
                            ((self.view_w - wide_w) / 2).max(scale_dp(8, dpi)).min(left);
                        (wide_left, wide_w)
                    } else {
                        (left, max_w)
                    };
                    y = self.render_table(headers, alignments, rows, tbl_left, y, tbl_max_w);
                    y += scale_dp(12, dpi);
                }
                DocBlock::ThematicBreak => {
                    self.fill_box(
                        left,
                        y + scale_dp(6, dpi),
                        left + max_w,
                        y + scale_dp(8, dpi),
                        self.palette.border,
                    );
                    y += scale_dp(18, dpi);
                }
                DocBlock::Frontmatter { entries } => {
                    let headers = vec![
                        vec![DocSpan::plain("Property")],
                        vec![DocSpan::plain("Value")],
                    ];
                    let aligns = vec![Align::Left, Align::Left];
                    let rows: Vec<Vec<Vec<DocSpan>>> = entries
                        .iter()
                        .map(|(k, v)| vec![vec![DocSpan::plain(k)], vec![DocSpan::plain(v)]])
                        .collect();
                    y = self.render_table(&headers, &aligns, &rows, left, y, max_w);
                    y += scale_dp(10, dpi);
                }
                DocBlock::Badge { label, ok, detail } => {
                    let raw = format!("{label} — {detail}");
                    let pad_x = scale_dp(10, dpi);
                    let pad_y = scale_dp(4, dpi);
                    let text_budget = (max_w - pad_x * 2).max(scale_dp(40, dpi));
                    let badge_text = self.clip_with_ellipsis(&raw, self.fonts.small, text_budget);
                    let (bw, bh) = self.measure(&badge_text, self.fonts.small);
                    self.draw_round_card(
                        left,
                        y,
                        (left + bw + pad_x * 2).min(left + max_w),
                        y + bh + pad_y * 2,
                        self.palette.surface_bg,
                        self.palette.border,
                    );
                    let fg = if *ok {
                        self.palette.alert_tip
                    } else {
                        self.palette.alert_caution
                    };
                    self.draw_text_at(left + pad_x, y + pad_y, &badge_text, self.fonts.small, fg);
                    y += bh + scale_dp(16, dpi);
                }
                DocBlock::LogLine { level, text, .. } => {
                    let fg = match level.as_str() {
                        "ERROR" | "FATAL" => self.palette.alert_caution,
                        "WARN" => self.palette.alert_warning,
                        "INFO" => self.palette.alert_note,
                        "DEBUG" => self.palette.text_muted,
                        _ => self.palette.text_primary,
                    };
                    let spans = [DocSpan::plain(text)];
                    y = self.render_spans(&spans, left, y, max_w, Some(self.fonts.code), fg);
                }
                DocBlock::DiffLine {
                    kind,
                    text,
                    source_line,
                } => {
                    if matches!(kind, DiffLineKind::Header | DiffLineKind::Hunk)
                        && !self.dry_run
                        && self.record_anchors
                    {
                        self.anchors.push((*source_line, y));
                    }
                    let (bg, fg) = match kind {
                        DiffLineKind::Added => {
                            (Some(self.palette.diff_add_bg), self.palette.text_primary)
                        }
                        DiffLineKind::Removed => {
                            (Some(self.palette.diff_del_bg), self.palette.text_primary)
                        }
                        DiffLineKind::Hunk => (Some(self.palette.surface_bg), self.palette.accent),
                        DiffLineKind::Header => (None, self.palette.text_muted),
                        DiffLineKind::Context => (None, self.palette.text_primary),
                    };
                    if let Some(bg_c) = bg {
                        self.fill_box(left, y, left + max_w, y + self.line_h, bg_c);
                    }
                    let pad = scale_dp(4, dpi);
                    let clipped = self.clip_with_ellipsis(
                        text,
                        self.fonts.code,
                        (max_w - pad * 2).max(scale_dp(40, dpi)),
                    );
                    self.draw_text_at(left + pad, y, &clipped, self.fonts.code, fg);
                    y += self.line_h;
                }
            }
        }
        y
    }
}

pub struct ReaderPaintOpts<'a> {
    pub doc_gen: u64,
    pub zoom_percent: i32,
    pub find_query: &'a str,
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
            // Break-UI #15: Muted centered empty-state message for 0-byte files
            let mut empty_r = RECT {
                left: col_left,
                top: (h / 3).max(scale_dp(24, dpi)),
                right: col_left + col_w,
                bottom: (h / 3).max(scale_dp(24, dpi)) + base_line_h * 2,
            };
            let old_f = SelectObject(mem_dc, opts.fonts.body);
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
            if cache_hit {
                let range = visible_block_range(
                    &state.block_tops,
                    &state.block_bottoms,
                    state.scroll_y,
                    h,
                    scale_dp(VIEWPORT_CULL_MARGIN_DP, dpi),
                );
                for idx in range {
                    let _ = ctx.render_blocks(
                        &doc.blocks[idx..idx + 1],
                        col_left,
                        state.block_tops[idx],
                        col_w,
                    );
                }
            } else {
                let mut y = scale_dp(20, dpi);
                for block in &doc.blocks {
                    state.block_tops.push(y);
                    y = ctx.render_blocks(std::slice::from_ref(block), col_left, y, col_w);
                    state.block_bottoms.push(y);
                }
                state.content_height = y + scale_dp(32, dpi);
                state.layout_key = cache_key;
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
    if text.is_empty() {
        return text;
    }
    let (full_w, _) = ctx.measure(text, font);
    if full_w <= max_px {
        return text;
    }
    let mut ends: Vec<usize> = text.char_indices().map(|(i, c)| i + c.len_utf8()).collect();
    if ends.is_empty() {
        return text;
    }
    let mut lo = 0usize;
    let mut hi = ends.len();
    let mut best = 1usize; // always advance at least 1 char to avoid infinite loop
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let end = ends[mid];
        let (w, _) = ctx.measure(&text[..end], font);
        if w <= max_px {
            best = mid + 1;
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let idx = best.saturating_sub(1).min(ends.len() - 1);
    let end = ends.swap_remove(idx);
    &text[..end]
}
