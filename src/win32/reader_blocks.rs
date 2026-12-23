//! Block-level GDI layout and rendering for `Document` AST blocks inside `PaintCtx`.

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    DrawTextW, SelectObject, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER,
};

use crate::win32::reader_state::ReaderHit;
use crate::win32::reader_view::PaintCtx;
use crate::win32::to_wide;
use notezero::core::design_tokens::scale_dp;
use notezero::core::inline_diff::{pair_hunk_lines, InlineDiffSpan};
use notezero::core::reader::{AlertKind, DiffLineKind, DocBlock, DocSpan};
use notezero::core::syntax::{tokenize_code_line, SyntaxTokenKind};

const GLYPH_CHECKMARK: &str = "\u{E73E}";

pub(crate) fn compute_diff_inline_spans(blocks: &[DocBlock]) -> Vec<Option<Vec<InlineDiffSpan>>> {
    let has_diff = blocks.iter().any(|b| {
        matches!(
            b,
            DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                ..
            }
        )
    });
    if !has_diff {
        return Vec::new();
    }
    let mut out: Vec<Option<Vec<InlineDiffSpan>>> = vec![None; blocks.len()];
    let mut i = 0usize;
    while i < blocks.len() {
        let mut rem_idx = Vec::new();
        let mut rem_txt = Vec::new();
        while i < blocks.len() {
            if let DocBlock::DiffLine {
                kind: DiffLineKind::Removed,
                text,
                ..
            } = &blocks[i]
            {
                rem_idx.push(i);
                rem_txt.push(text.as_str());
                i += 1;
            } else {
                break;
            }
        }
        if rem_idx.is_empty() {
            i += 1;
            continue;
        }
        let mut add_idx = Vec::new();
        let mut add_txt = Vec::new();
        while i < blocks.len() {
            if let DocBlock::DiffLine {
                kind: DiffLineKind::Added,
                text,
                ..
            } = &blocks[i]
            {
                add_idx.push(i);
                add_txt.push(text.as_str());
                i += 1;
            } else {
                break;
            }
        }
        if !add_idx.is_empty() {
            for pair in pair_hunk_lines(&rem_txt, &add_txt) {
                if let Some(&bi) = rem_idx.get(pair.removed_idx) {
                    out[bi] = Some(pair.removed_spans);
                }
                if let Some(&bi) = add_idx.get(pair.added_idx) {
                    out[bi] = Some(pair.added_spans);
                }
            }
        }
    }
    out
}

impl<'a> PaintCtx<'a> {
    pub(crate) fn render_blocks(
        &mut self,
        blocks: &[DocBlock],
        left: i32,
        y: i32,
        max_w: i32,
    ) -> i32 {
        let diff_spans = if self.dry_run {
            Vec::new()
        } else {
            compute_diff_inline_spans(blocks)
        };
        self.render_blocks_with_diff(blocks, &diff_spans, left, y, max_w)
    }

    pub(crate) fn render_blocks_with_diff(
        &mut self,
        blocks: &[DocBlock],
        diff_spans: &[Option<Vec<InlineDiffSpan>>],
        left: i32,
        mut y: i32,
        max_w: i32,
    ) -> i32 {
        let dpi = self.dpi;
        for (block_idx, block) in blocks.iter().enumerate() {
            match block {
                DocBlock::Heading {
                    level,
                    source_line,
                    spans,
                } => {
                    let font = self.fonts.for_heading(*level);
                    let top_gap = if y <= scale_dp(28, dpi) {
                        scale_dp(4, dpi)
                    } else if *level <= 2 {
                        scale_dp(18, dpi)
                    } else {
                        scale_dp(12, dpi)
                    };
                    y += top_gap;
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
                        y += scale_dp(10, dpi);
                    } else {
                        y += scale_dp(6, dpi);
                    }
                }
                DocBlock::Paragraph { spans, .. } => {
                    if let Some((alt, url)) =
                        notezero::core::reader_image::extract_standalone_image(spans)
                    {
                        if let Some(ny) = crate::win32::reader_image::render_standalone_image(
                            self, alt, url, left, y, max_w,
                        ) {
                            y = ny;
                        } else {
                            y = self.render_spans(
                                spans,
                                left,
                                y,
                                max_w,
                                None,
                                self.palette.text_primary,
                            );
                            y += scale_dp(12, dpi);
                        }
                    } else {
                        y = self.render_spans(
                            spans,
                            left,
                            y,
                            max_w,
                            None,
                            self.palette.text_primary,
                        );
                        y += scale_dp(12, dpi);
                    }
                }
                DocBlock::CodeBlock { lang, code, .. } => {
                    let top = y;
                    let header_h = scale_dp(26, dpi);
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
                    if !self.dry_run {
                        // 1-click Fluent 2 "Copy" pill in the top-right corner of every code block
                        let (copy_tw, _) = self.measure("Copy", self.fonts.small);
                        let pill_w = copy_tw + scale_dp(16, dpi);
                        let pill_h = scale_dp(20, dpi);
                        let pill_r = left + max_w - scale_dp(8, dpi);
                        let pill_l = (pill_r - pill_w).max(left + pad);
                        let pill_t = top + scale_dp(4, dpi);
                        let pill_b = pill_t + pill_h;
                        if !lang.is_empty() {
                            let lang_max_w = (pill_l - (left + pad) - scale_dp(8, dpi)).max(0);
                            if lang_max_w >= scale_dp(16, dpi) {
                                let clipped_lang =
                                    self.clip_with_ellipsis(lang, self.fonts.small, lang_max_w);
                                self.draw_text_at(
                                    left + pad,
                                    top + scale_dp(5, dpi),
                                    &clipped_lang,
                                    self.fonts.small,
                                    self.palette.text_muted,
                                );
                            }
                        }
                        if pill_r - pill_l >= scale_dp(32, dpi) {
                            self.draw_round_card(
                                pill_l,
                                pill_t,
                                pill_r,
                                pill_b,
                                self.palette.surface_bg,
                                self.palette.border,
                            );
                            self.draw_text_at(
                                pill_l + scale_dp(8, dpi),
                                pill_t + scale_dp(2, dpi),
                                "Copy",
                                self.fonts.small,
                                self.palette.text_muted,
                            );
                            self.push_hit(
                                pill_l,
                                pill_t,
                                pill_r,
                                pill_b,
                                ReaderHit::CopyCode {
                                    code: code.clone(),
                                    lang: lang.clone(),
                                },
                            );
                        }
                    }
                    let mut cy = top + header_h + scale_dp(4, dpi);
                    let code_w = (max_w - pad * 2).max(scale_dp(40, dpi));
                    let cull_pad = scale_dp(64, dpi);
                    for (lidx, line) in code_lines.iter().enumerate() {
                        if self.is_structured_config && !self.dry_run && self.record_anchors {
                            self.anchors.push((lidx + 1, cy));
                        }
                        if self.dry_run
                            || cy + code_h < self.scroll_y - cull_pad
                            || cy > self.scroll_y + self.view_h + cull_pad
                        {
                            cy += code_h;
                            continue;
                        }
                        let clipped = self.clip_with_ellipsis(line, self.fonts.code, code_w);
                        if lang.is_empty() {
                            self.draw_text_at(
                                left + pad,
                                cy,
                                &clipped,
                                self.fonts.code,
                                self.palette.text_primary,
                            );
                        } else {
                            let mut sx = left + pad;
                            for span in tokenize_code_line(lang, &clipped) {
                                let slice = &clipped[span.start..span.end];
                                let color = match span.kind {
                                    SyntaxTokenKind::Keyword => self.palette.accent,
                                    SyntaxTokenKind::StringLit => self.palette.alert_tip,
                                    SyntaxTokenKind::Comment => self.palette.text_muted,
                                    SyntaxTokenKind::Number => self.palette.alert_warning,
                                    SyntaxTokenKind::TypeName => self.palette.alert_important,
                                    SyntaxTokenKind::MacroOrAttr => self.palette.alert_note,
                                    SyntaxTokenKind::Plain => self.palette.text_primary,
                                };
                                self.draw_text_at(sx, cy, slice, self.fonts.code, color);
                                sx += self.measure(slice, self.fonts.code).0;
                            }
                        }
                        cy += code_h;
                    }
                    y = top + box_h + scale_dp(14, dpi);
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
                    if let Some(ny) = crate::win32::reader_image::try_render_mermaid_block(
                        self, inner, left, y, max_w,
                    ) {
                        y = ny;
                        continue;
                    }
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
                    y = card_bottom + scale_dp(14, dpi);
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
                    y += scale_dp(16, dpi);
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
                DocBlock::MathBlock { latex, .. } => {
                    y = crate::win32::reader_image::render_math_block(self, latex, left, y, max_w);
                }
                DocBlock::Frontmatter { entries } => {
                    y = self.render_frontmatter(entries, left, y, max_w);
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
                    let spans_opt = diff_spans.get(block_idx).and_then(|s| s.as_deref());
                    if let Some(spans) = spans_opt {
                        let (em_bg, em_fg) = match kind {
                            DiffLineKind::Added => {
                                (self.palette.pill_ok_bg, self.palette.pill_ok_fg)
                            }
                            _ => (self.palette.pill_err_bg, self.palette.pill_err_fg),
                        };
                        let right_lim = left + max_w - pad;
                        let mut cx = left + pad;
                        for sp in spans {
                            if cx >= right_lim {
                                break;
                            }
                            if let Some(seg) = text.get(sp.start..sp.end) {
                                let clipped = self.clip_with_ellipsis(
                                    seg,
                                    self.fonts.code,
                                    (right_lim - cx).max(scale_dp(12, dpi)),
                                );
                                let (sw, _) = self.measure(&clipped, self.fonts.code);
                                if sp.emphasized && sw > 0 {
                                    self.fill_box(
                                        cx,
                                        y + 1,
                                        (cx + sw).min(right_lim),
                                        y + self.line_h - 1,
                                        em_bg,
                                    );
                                }
                                let seg_fg = if sp.emphasized { em_fg } else { fg };
                                self.draw_text_at(cx, y, &clipped, self.fonts.code, seg_fg);
                                cx += sw;
                            }
                        }
                    } else {
                        let clipped = self.clip_with_ellipsis(
                            text,
                            self.fonts.code,
                            (max_w - pad * 2).max(scale_dp(40, dpi)),
                        );
                        self.draw_text_at(left + pad, y, &clipped, self.fonts.code, fg);
                    }
                    y += self.line_h;
                }
            }
        }
        y
    }
}
