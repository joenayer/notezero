//! Double-buffered ClearType GDI native reader for RustyPad's `Document` AST.
//! Features responsive centered column (320px–780px), char-boundary wrapping, H1–H6,
//! inline styles, code pills, fenced code cards, callout alerts, nested blockquotes,
//! clickable task checkboxes, aligned striped tables, CVE-2026-20841-guarded clickable
//! links, Find-in-page highlights, scroll, zoom, and copy support.

use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DT_CENTER,
    DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject,
    DrawTextW, ExtTextOutW, FillRect, GetTextExtentPoint32W, HDC, HFONT, LineTo, MoveToEx,
    PS_SOLID, RoundRect, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};

use rustypad::core::reader::{
    AlertKind, Align, DiffLineKind, DocBlock, DocSpan, Document, OutlineEntry, spans_plain_text,
};
use rustypad::core::security::is_safe_link;
use crate::win32::theme::{Palette, ReaderFonts};
use crate::win32::to_wide;

#[derive(Debug, Clone)]
pub enum ReaderHit {
    Link(String),
    TaskCheckbox(usize),
}

#[derive(Clone)]
struct HitRegion {
    rect: RECT,
    target: ReaderHit,
}

#[derive(Default)]
pub struct ReaderViewState {
    pub scroll_y: i32,
    pub content_height: i32,
    pub anchors: Vec<(usize, i32)>,
    hits: Vec<HitRegion>,
}

impl ReaderViewState {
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
}

struct PaintCtx<'a> {
    dc: HDC,
    palette: &'a Palette,
    fonts: &'a ReaderFonts,
    find_query: &'a str,
    origin_x: i32,
    origin_y: i32,
    scroll_y: i32,
    view_h: i32,
    hits: &'a mut Vec<HitRegion>,
    anchors: &'a mut Vec<(usize, i32)>,
    line_h: i32,
}

impl<'a> PaintCtx<'a> {
    fn measure(&self, text: &str, font: HFONT) -> (i32, i32) {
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

    fn draw_text_at(&self, x: i32, y_doc: i32, text: &str, font: HFONT, color: u32) {
        let sy = y_doc - self.scroll_y;
        if sy + 64 < 0 || sy > self.view_h + 32 {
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

    fn fill_box(&self, left: i32, top_doc: i32, right: i32, bottom_doc: i32, color: u32) {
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

    fn draw_round_card(&self, left: i32, top_doc: i32, right: i32, bottom_doc: i32, fill: u32) {
        let st = top_doc - self.scroll_y;
        let sb = bottom_doc - self.scroll_y;
        if sb < 0 || st > self.view_h {
            return;
        }
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, self.palette.border);
            let brush = CreateSolidBrush(fill);
            let old_p = SelectObject(self.dc, pen);
            let old_b = SelectObject(self.dc, brush);
            RoundRect(self.dc, left, st, right, sb, 8, 8);
            SelectObject(self.dc, old_p);
            SelectObject(self.dc, old_b);
            DeleteObject(pen);
            DeleteObject(brush);
        }
    }

    fn push_hit(&mut self, left: i32, top_doc: i32, right: i32, bottom_doc: i32, target: ReaderHit) {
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

    /// Renders wrapped spans inside `[left, left + max_w]` with char-boundary fallback for
    /// long unbroken tokens and Find-in-page highlight pills. Returns the new `y_doc`.
    fn render_spans(
        &mut self,
        spans: &[DocSpan],
        left: i32,
        mut y_doc: i32,
        max_w: i32,
        override_font: Option<HFONT>,
        base_color: u32,
    ) -> i32 {
        let max_w = max_w.max(60);
        let mut x = left;
        let mut row_h = self.line_h;
        let query_lower = self.find_query.to_ascii_lowercase();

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
                    y_doc += row_h + 2;
                    continue;
                }
                let pad = if span.style.code { 6 } else { 0 };
                let mut slice = part;
                while !slice.is_empty() {
                    let (tw, th) = self.measure(slice, font);
                    row_h = row_h.max(th);
                    if x > left && x + tw + pad > left + max_w {
                        x = left;
                        y_doc += row_h + 2;
                    }
                    // Char-boundary wrap if a single token exceeds max_w
                    let avail = (left + max_w - x - pad).max(24);
                    let chunk = if tw > avail {
                        fit_prefix_chars(self, slice, font, avail)
                    } else {
                        slice
                    };
                    let (cw, ch) = self.measure(chunk, font);
                    row_h = row_h.max(ch);

                    // Find-in-page highlight
                    if !query_lower.is_empty()
                        && chunk.to_ascii_lowercase().contains(&query_lower)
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
                        y_doc += row_h + 2;
                    }
                }
            }
        }
        y_doc + row_h + 4
    }

    fn render_blocks(&mut self, blocks: &[DocBlock], left: i32, mut y: i32, max_w: i32) -> i32 {
        for block in blocks {
            match block {
                DocBlock::Heading {
                    level,
                    source_line,
                    spans,
                } => {
                    let font = self.fonts.for_heading(*level);
                    y += if *level <= 2 { 10 } else { 6 };
                    self.anchors.push((*source_line, y));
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
                        y += 8;
                    } else {
                        y += 4;
                    }
                }
                DocBlock::Paragraph { spans, .. } => {
                    y = self.render_spans(spans, left, y, max_w, None, self.palette.text_primary);
                    y += 8;
                }
                DocBlock::CodeBlock { lang, code, .. } => {
                    let top = y;
                    let header_h = if lang.is_empty() { 8 } else { 24 };
                    let code_lines: Vec<&str> = code.lines().collect();
                    let line_count = code_lines.len().max(1) as i32;
                    let code_h = (self.line_h - 1).max(15);
                    let box_h = header_h + line_count * code_h + 14;
                    self.draw_round_card(left, top, left + max_w, top + box_h, self.palette.code_bg);
                    if !lang.is_empty() {
                        self.draw_text_at(
                            left + 12,
                            top + 5,
                            lang,
                            self.fonts.small,
                            self.palette.text_muted,
                        );
                    }
                    let mut cy = top + header_h + 4;
                    for (lidx, line) in code_lines.iter().enumerate() {
                        self.anchors.push((lidx + 1, cy));
                        let clipped = fit_prefix_chars(self, line, self.fonts.code, max_w - 24);
                        self.draw_text_at(
                            left + 12,
                            cy,
                            clipped,
                            self.fonts.code,
                            self.palette.text_primary,
                        );
                        cy += code_h;
                    }
                    y = top + box_h + 10;
                }
                DocBlock::BlockQuote { blocks: inner, .. } => {
                    let top = y;
                    let end_y = self.render_blocks(inner, left + 18, y + 2, (max_w - 18).max(80));
                    self.fill_box(left + 4, top, left + 8, end_y - 4, self.palette.border);
                    y = end_y + 4;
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
                    let est_h = (inner.len().max(1) as i32) * (self.line_h + 10) + self.line_h + 16;
                    self.draw_round_card(
                        left,
                        top,
                        left + max_w,
                        top + est_h,
                        self.palette.callout_bg,
                    );
                    self.draw_text_at(left + 16, top + 8, kind.label(), self.fonts.bold, accent);
                    let end_y = self.render_blocks(
                        inner,
                        left + 16,
                        top + self.line_h + 12,
                        (max_w - 26).max(80),
                    );
                    let card_bottom = end_y.max(top + est_h);
                    self.fill_box(left, top + 2, left + 4, card_bottom - 2, accent);
                    y = card_bottom + 10;
                }
                DocBlock::List { items } => {
                    for item in items {
                        let indent = i32::from(item.depth.min(6)) * 18;
                        let ix = left + indent;
                        if let Some(checked) = item.task {
                            let box_top = y + 3;
                            self.draw_round_card(
                                ix,
                                box_top,
                                ix + 15,
                                box_top + 15,
                                if checked {
                                    self.palette.accent
                                } else {
                                    self.palette.window_bg
                                },
                            );
                            if checked {
                                self.draw_text_at(
                                    ix + 3,
                                    box_top - 1,
                                    "✓",
                                    self.fonts.small,
                                    self.palette.accent_fg,
                                );
                            }
                            self.push_hit(
                                ix - 2,
                                box_top - 2,
                                ix + 18,
                                box_top + 18,
                                ReaderHit::TaskCheckbox(item.source_line),
                            );
                        } else {
                            let marker = if item.ordered {
                                format!("{}.", item.index)
                            } else {
                                "•".to_owned()
                            };
                            self.draw_text_at(
                                ix + 2,
                                y,
                                &marker,
                                self.fonts.bold,
                                self.palette.text_muted,
                            );
                        }
                        y = self.render_spans(
                            &item.spans,
                            ix + 22,
                            y,
                            (max_w - indent - 22).max(80),
                            None,
                            self.palette.text_primary,
                        );
                    }
                    y += 8;
                }
                DocBlock::Table {
                    headers,
                    alignments,
                    rows,
                    ..
                } => {
                    y = self.render_table(headers, alignments, rows, left, y, max_w);
                    y += 12;
                }
                DocBlock::ThematicBreak => {
                    self.fill_box(left, y + 6, left + max_w, y + 8, self.palette.border);
                    y += 18;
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
                    y += 10;
                }
                DocBlock::Badge { label, ok, detail } => {
                    let badge_text = format!("{label} — {detail}");
                    let (bw, bh) = self.measure(&badge_text, self.fonts.small);
                    self.draw_round_card(
                        left,
                        y,
                        (left + bw + 20).min(left + max_w),
                        y + bh + 8,
                        self.palette.surface_bg,
                    );
                    let fg = if *ok {
                        self.palette.alert_tip
                    } else {
                        self.palette.alert_caution
                    };
                    self.draw_text_at(left + 10, y + 4, &badge_text, self.fonts.small, fg);
                    y += bh + 16;
                }
                DocBlock::LogLine { level, text, .. } => {
                    let fg = match level.as_str() {
                        "ERROR" | "FATAL" => self.palette.alert_caution,
                        "WARN" => self.palette.alert_warning,
                        "INFO" => self.palette.alert_note,
                        "DEBUG" => self.palette.text_muted,
                        _ => self.palette.text_primary,
                    };
                    let clipped = fit_prefix_chars(self, text, self.fonts.code, max_w);
                    self.draw_text_at(left, y, clipped, self.fonts.code, fg);
                    y += self.line_h;
                }
                DocBlock::DiffLine {
                    kind,
                    text,
                    source_line,
                } => {
                    if matches!(kind, DiffLineKind::Header | DiffLineKind::Hunk) {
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
                    let clipped = fit_prefix_chars(self, text, self.fonts.code, max_w - 8);
                    self.draw_text_at(left + 4, y, clipped, self.fonts.code, fg);
                    y += self.line_h;
                }
            }
        }
        y
    }

    fn compute_table_col_widths(
        &self,
        headers: &[Vec<DocSpan>],
        rows: &[Vec<Vec<DocSpan>>],
        max_w: i32,
    ) -> Vec<i32> {
        let cols = headers.len().max(1);
        let cell_pad = 18;
        let min_floor = (max_w / cols as i32).clamp(36, 56);
        let mut desired = vec![min_floor; cols];
        for (c, cell) in headers.iter().enumerate().take(cols) {
            let txt = spans_plain_text(cell);
            let (tw, _) = self.measure(&txt, self.fonts.bold);
            desired[c] = desired[c].max(tw + cell_pad);
        }
        for row in rows.iter().take(64) {
            for (c, cell) in row.iter().enumerate().take(cols) {
                let txt = spans_plain_text(cell);
                let (tw, _) = self.measure(&txt, self.fonts.body);
                desired[c] = desired[c].max(tw + cell_pad);
            }
        }
        let total: i32 = desired.iter().sum();
        if total <= max_w {
            let extra = max_w - total;
            let mut widths = desired;
            let mut used = 0i32;
            for (i, w) in widths.iter_mut().enumerate() {
                if i + 1 == cols {
                    *w += extra - used;
                } else {
                    let add = ((extra as i64 * *w as i64) / total.max(1) as i64) as i32;
                    *w += add;
                    used += add;
                }
            }
            return widths;
        }
        // Shrink proportionally from columns above `min_floor` so short columns never truncate.
        let excess = total - max_w;
        let shrinkable: i32 = desired.iter().map(|&w| (w - min_floor).max(0)).sum();
        let mut widths = desired;
        if shrinkable > 0 {
            let mut shrunk = 0i32;
            for w in &mut widths {
                let room = (*w - min_floor).max(0);
                if room > 0 {
                    let cut = (((excess as i64 * room as i64) / shrinkable as i64) as i32).min(room);
                    *w -= cut;
                    shrunk += cut;
                }
            }
            let mut rem = excess - shrunk;
            while rem > 0 {
                if let Some(widest) = widths.iter_mut().filter(|w| **w > min_floor).max() {
                    *widest -= 1;
                    rem -= 1;
                } else {
                    break;
                }
            }
        }
        widths
    }

    fn render_table(
        &self,
        headers: &[Vec<DocSpan>],
        alignments: &[Align],
        rows: &[Vec<Vec<DocSpan>>],
        left: i32,
        mut y: i32,
        max_w: i32,
    ) -> i32 {
        let cols = headers.len().max(1);
        let col_widths = self.compute_table_col_widths(headers, rows, max_w);
        let mut col_x = Vec::with_capacity(cols);
        let mut cx = left;
        for &w in &col_widths {
            col_x.push(cx);
            cx += w;
        }
        let table_right = cx.max(left + max_w);
        let row_h = self.line_h + 10;

        // Header row
        self.fill_box(left, y, table_right, y + row_h, self.palette.surface_bg);
        for (c, cell) in headers.iter().enumerate().take(cols) {
            let txt = spans_plain_text(cell);
            let align = alignments.get(c).copied().unwrap_or(Align::Left);
            self.draw_cell(
                RECT {
                    left: col_x[c],
                    top: y,
                    right: col_x[c] + col_widths[c],
                    bottom: y + row_h,
                },
                &txt,
                self.fonts.bold,
                align,
            );
        }
        self.fill_box(left, y + row_h - 1, table_right, y + row_h, self.palette.border);
        y += row_h;

        // Body rows (striped)
        for (r_idx, row) in rows.iter().enumerate() {
            let sy = y - self.scroll_y;
            if sy <= self.view_h && sy + row_h >= 0 {
                if r_idx % 2 == 1 {
                    self.fill_box(
                        left,
                        y,
                        table_right,
                        y + row_h,
                        self.palette.table_stripe_bg,
                    );
                }
                for (c, cell) in row.iter().enumerate().take(cols) {
                    let txt = spans_plain_text(cell);
                    let align = alignments.get(c).copied().unwrap_or(Align::Left);
                    self.draw_cell(
                        RECT {
                            left: col_x[c],
                            top: y,
                            right: col_x[c] + col_widths[c],
                            bottom: y + row_h,
                        },
                        &txt,
                        self.fonts.body,
                        align,
                    );
                }
                self.fill_box(left, y + row_h - 1, table_right, y + row_h, self.palette.border);
            }
            y += row_h;
        }
        y
    }

    fn draw_cell(&self, cell_doc: RECT, text: &str, font: HFONT, align: Align) {
        let sy = cell_doc.top - self.scroll_y;
        let h = cell_doc.bottom - cell_doc.top;
        if sy + h < 0 || sy > self.view_h {
            return;
        }
        let mut r = RECT {
            left: cell_doc.left + 6,
            top: sy + 2,
            right: (cell_doc.right - 6).max(cell_doc.left + 8),
            bottom: sy + h - 2,
        };
        if let Some((pill_bg, pill_fg)) = self.palette.status_pill_colors(text) {
            let (tw, _) = self.measure(text.trim(), self.fonts.small);
            let pill_w = (tw + 14).min((r.right - r.left).max(24));
            let pill_l = match align {
                Align::Center => r.left + ((r.right - r.left) - pill_w) / 2,
                Align::Right => r.right - pill_w,
                Align::Left => r.left,
            };
            let mut pr = RECT {
                left: pill_l,
                top: sy + 4,
                right: pill_l + pill_w,
                bottom: sy + h - 4,
            };
            unsafe {
                let pen = CreatePen(PS_SOLID, 1, pill_bg);
                let brush = CreateSolidBrush(pill_bg);
                let op = SelectObject(self.dc, pen);
                let ob = SelectObject(self.dc, brush);
                RoundRect(self.dc, pr.left, pr.top, pr.right, pr.bottom, 10, 10);
                SelectObject(self.dc, op);
                SelectObject(self.dc, ob);
                DeleteObject(pen);
                DeleteObject(brush);
                let old_f = SelectObject(self.dc, self.fonts.small);
                SetTextColor(self.dc, pill_fg);
                let wtxt = to_wide(text.trim());
                DrawTextW(
                    self.dc,
                    wtxt.as_ptr(),
                    -1,
                    &mut pr,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                SelectObject(self.dc, old_f);
            }
            return;
        }
        let flags = match align {
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
            Align::Left => DT_LEFT,
        } | DT_VCENTER
            | DT_SINGLELINE
            | DT_END_ELLIPSIS;
        let tw = to_wide(text);
        unsafe {
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, self.palette.text_primary);
            DrawTextW(self.dc, tw.as_ptr(), -1, &mut r, flags);
            SelectObject(self.dc, old);
        }
    }
}

/// Paints the full `Document` into `rect` using double-buffered ClearType GDI.
pub fn paint_reader_view(
    hdc: HDC,
    rect: RECT,
    doc: &Document,
    state: &mut ReaderViewState,
    palette: &Palette,
    zoom_percent: i32,
    find_query: &str,
) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let local_rect = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    let fonts = ReaderFonts::create(zoom_percent);
    state.hits.clear();
    state.anchors.clear();

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg_brush = CreateSolidBrush(palette.window_bg);
        FillRect(mem_dc, &local_rect, bg_brush);
        DeleteObject(bg_brush);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let col_w = if w >= 352 {
            (w - 32).clamp(320, 780)
        } else {
            (w - 16).max(120)
        };
        let col_left = ((w - col_w) / 2).max(8);
        let base_line_h = ((20.0 * (zoom_percent.clamp(25, 500) as f32 / 100.0)).round() as i32).max(14);

        let mut ctx = PaintCtx {
            dc: mem_dc,
            palette,
            fonts: &fonts,
            find_query,
            origin_x: rect.left,
            origin_y: rect.top,
            scroll_y: state.scroll_y,
            view_h: h,
            hits: &mut state.hits,
            anchors: &mut state.anchors,
            line_h: base_line_h,
        };

        let end_y = ctx.render_blocks(&doc.blocks, col_left, 20, col_w);
        state.content_height = end_y + 32;

        // Subtle scrollbar indicator on right edge
        if state.content_height > h {
            let track_h = h - 8;
            let thumb_h = ((h as f32 / state.content_height as f32) * track_h as f32)
                .round()
                .clamp(24.0, track_h as f32) as i32;
            let max_s = (state.content_height - h).max(1);
            let thumb_y = 4 + ((state.scroll_y as f32 / max_s as f32) * (track_h - thumb_h) as f32) as i32;
            let sb_brush = CreateSolidBrush(palette.border);
            let sb_r = RECT {
                left: w - 8,
                top: thumb_y,
                right: w - 2,
                bottom: thumb_y + thumb_h,
            };
            FillRect(mem_dc, &sb_r, sb_brush);
            DeleteObject(sb_brush);
        }

        // Left border separator when in Split view (harmless hairline if offset > 0)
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

fn split_tokens(text: &str) -> Vec<&str> {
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

fn fit_prefix_chars<'a>(ctx: &PaintCtx<'_>, text: &'a str, font: HFONT, max_px: i32) -> &'a str {
    if text.is_empty() {
        return text;
    }
    let mut best_end = 0;
    for (idx, ch) in text.char_indices() {
        let next_end = idx + ch.len_utf8();
        let (w, _) = ctx.measure(&text[..next_end], font);
        if w > max_px && best_end > 0 {
            return &text[..best_end];
        }
        best_end = next_end;
        if w > max_px {
            return &text[..best_end];
        }
    }
    text
}
