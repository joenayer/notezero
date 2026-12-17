//! DPI-scaled table layout and rendering for `reader_view`, including Break-UI #3 wide-table
//! clamping (`table_right <= left + max_w` even for 10+ columns) and Fluent status pills.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, SelectObject, SetTextColor, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HFONT,
};

use crate::win32::fluent_draw::fill_round_rect;
use crate::win32::reader_view::PaintCtx;
use crate::win32::to_wide;
use notezero::core::design_tokens::scale_dp;
use notezero::core::reader::{spans_plain_text, Align, DocSpan};

impl<'a> PaintCtx<'a> {
    pub(crate) fn compute_table_col_widths(
        &self,
        headers: &[Vec<DocSpan>],
        rows: &[Vec<Vec<DocSpan>>],
        max_w: i32,
    ) -> Vec<i32> {
        let cols = headers.len().max(1);
        let max_w = max_w.max(cols as i32 * 16);
        let cell_pad = scale_dp(18, self.dpi);
        let floor_cap = scale_dp(56, self.dpi);
        let floor_min = scale_dp(28, self.dpi);
        let per_col_max = (max_w / cols as i32).max(16);
        let min_floor = per_col_max.min(floor_cap).max(floor_min.min(per_col_max));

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

        // Shrink proportionally from columns above `min_floor` so short columns never truncate,
        // and guarantee total width strictly fits within `max_w` (Break-UI #3).
        let excess = total - max_w;
        let shrinkable: i32 = desired.iter().map(|&w| (w - min_floor).max(0)).sum();
        let mut widths = desired;
        if shrinkable > 0 {
            let mut shrunk = 0i32;
            for w in &mut widths {
                let room = (*w - min_floor).max(0);
                if room > 0 {
                    let cut =
                        (((excess as i64 * room as i64) / shrinkable as i64) as i32).min(room);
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

        // Final hard clamp in case `cols * min_floor > max_w`
        let sum_after: i32 = widths.iter().sum();
        if sum_after > max_w {
            let mut rem = sum_after - max_w;
            while rem > 0 {
                if let Some(widest) = widths.iter_mut().filter(|w| **w > 16).max() {
                    *widest -= 1;
                    rem -= 1;
                } else {
                    break;
                }
            }
        }
        widths
    }

    fn measure_row_height(
        &mut self,
        cells: &[Vec<DocSpan>],
        col_widths: &[i32],
        override_font: Option<HFONT>,
    ) -> i32 {
        let min_h = self.line_h + scale_dp(10, self.dpi);
        let pad_x = scale_dp(6, self.dpi);
        let pad_y = scale_dp(5, self.dpi);
        let saved_dry = self.dry_run;
        self.dry_run = true;
        let mut max_h = min_h;
        for (c, cell) in cells.iter().enumerate().take(col_widths.len()) {
            let txt = spans_plain_text(cell);
            if self.palette.status_pill_colors(&txt).is_some() {
                continue;
            }
            let inner_w = (col_widths[c] - pad_x * 2).max(scale_dp(24, self.dpi));
            let end_y = self.render_spans(
                cell,
                0,
                0,
                inner_w,
                override_font,
                self.palette.text_primary,
            );
            max_h = max_h.max(end_y + pad_y * 2);
        }
        self.dry_run = saved_dry;
        max_h
    }

    pub(crate) fn render_table(
        &mut self,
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
        let table_right = cx.min(left + max_w);
        let header_h = self.measure_row_height(headers, &col_widths, Some(self.fonts.bold));

        // Header row
        self.fill_box(left, y, table_right, y + header_h, self.palette.surface_bg);
        for (c, cell) in headers.iter().enumerate().take(cols) {
            let align = alignments.get(c).copied().unwrap_or(Align::Left);
            self.draw_rich_cell(
                RECT {
                    left: col_x[c],
                    top: y,
                    right: (col_x[c] + col_widths[c]).min(table_right),
                    bottom: y + header_h,
                },
                cell,
                Some(self.fonts.bold),
                align,
            );
        }
        self.fill_box(
            left,
            y + header_h - 1,
            table_right,
            y + header_h,
            self.palette.border,
        );
        y += header_h;

        // Body rows (striped, dynamic wrapped height with rich spans)
        for (r_idx, row) in rows.iter().enumerate() {
            let row_h = self.measure_row_height(row, &col_widths, None);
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
                    let align = alignments.get(c).copied().unwrap_or(Align::Left);
                    self.draw_rich_cell(
                        RECT {
                            left: col_x[c],
                            top: y,
                            right: (col_x[c] + col_widths[c]).min(table_right),
                            bottom: y + row_h,
                        },
                        cell,
                        None,
                        align,
                    );
                }
                self.fill_box(
                    left,
                    y + row_h - 1,
                    table_right,
                    y + row_h,
                    self.palette.border,
                );
            }
            y += row_h;
        }
        y
    }

    fn draw_rich_cell(
        &mut self,
        cell_doc: RECT,
        spans: &[DocSpan],
        override_font: Option<HFONT>,
        align: Align,
    ) {
        if self.dry_run {
            return;
        }
        let sy = cell_doc.top - self.scroll_y;
        let h = cell_doc.bottom - cell_doc.top;
        if sy + h < 0 || sy > self.view_h {
            return;
        }
        let txt = spans_plain_text(spans);
        if self.palette.status_pill_colors(&txt).is_some() {
            self.draw_cell(
                cell_doc,
                &txt,
                override_font.unwrap_or(self.fonts.body),
                align,
            );
            return;
        }
        let pad_x = scale_dp(6, self.dpi);
        let pad_y = scale_dp(5, self.dpi);
        let inner_w = (cell_doc.right - cell_doc.left - pad_x * 2).max(scale_dp(24, self.dpi));
        let is_plain = spans.iter().all(|s| {
            !s.style.bold
                && !s.style.italic
                && !s.style.code
                && !s.style.strike
                && s.style.link.is_none()
        });
        let font = override_font.unwrap_or(self.fonts.body);
        if is_plain && align != Align::Left && self.find_query.is_empty() {
            let (tw, _) = self.measure(&txt, font);
            if tw <= inner_w {
                self.draw_cell(cell_doc, &txt, font, align);
                return;
            }
        }
        self.render_spans(
            spans,
            cell_doc.left + pad_x,
            cell_doc.top + pad_y,
            inner_w,
            override_font,
            self.palette.text_primary,
        );
    }

    fn draw_cell(&self, cell_doc: RECT, text: &str, font: HFONT, align: Align) {
        if self.dry_run {
            return;
        }
        let sy = cell_doc.top - self.scroll_y;
        let h = cell_doc.bottom - cell_doc.top;
        if sy + h < 0 || sy > self.view_h {
            return;
        }
        let pad_x = scale_dp(6, self.dpi);
        let pad_y = scale_dp(2, self.dpi);
        let mut r = RECT {
            left: cell_doc.left + pad_x,
            top: sy + pad_y,
            right: (cell_doc.right - pad_x).max(cell_doc.left + pad_x + 2),
            bottom: sy + h - pad_y,
        };
        if let Some((pill_bg, pill_fg)) = self.palette.status_pill_colors(text) {
            let (tw, _) = self.measure(text.trim(), self.fonts.small);
            let pill_pad = scale_dp(14, self.dpi);
            let pill_w = (tw + pill_pad).min((r.right - r.left).max(scale_dp(20, self.dpi)));
            let pill_l = match align {
                Align::Center => r.left + ((r.right - r.left) - pill_w) / 2,
                Align::Right => r.right - pill_w,
                Align::Left => r.left,
            };
            let v_pad = scale_dp(4, self.dpi);
            let mut pr = RECT {
                left: pill_l,
                top: sy + v_pad,
                right: pill_l + pill_w,
                bottom: sy + h - v_pad,
            };
            let pill_rad = ((pr.bottom - pr.top) / 2).max(scale_dp(4, self.dpi));
            fill_round_rect(self.dc, pr, pill_bg, pill_rad);
            unsafe {
                let old_f = SelectObject(self.dc, self.fonts.small);
                SetTextColor(self.dc, pill_fg);
                let wtxt = to_wide(text.trim());
                DrawTextW(
                    self.dc,
                    wtxt.as_ptr(),
                    -1,
                    &mut pr,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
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
            | DT_END_ELLIPSIS
            | DT_NOPREFIX;
        let tw = to_wide(text);
        unsafe {
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, self.palette.text_primary);
            DrawTextW(self.dc, tw.as_ptr(), -1, &mut r, flags);
            SelectObject(self.dc, old);
        }
    }
}
