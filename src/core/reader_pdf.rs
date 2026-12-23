//! Clean-room, zero-dependency pure-Rust PDF 1.4 exporter for NoteZero `Document` ASTs.
//!
//! Uses PDF built-in Type1 fonts (`/F1` Helvetica, `/F2` Helvetica-Bold, `/F3` Helvetica-Oblique,
//! `/F4` Courier) with automatic multi-page layout, `/Outlines` bookmarks for headings, shaded
//! code/math blocks, GFM tables, lists, blockquotes/alerts, page footers, and strict PDF string
//! literal escaping.

use crate::core::image_codec::DecodedImage;
use crate::core::mermaid_svg::parse_mermaid_alert_scene;
use crate::core::reader::{DocBlock, DocSpan, Document};
use crate::core::reader_image::{
    downscale_rgba, extract_standalone_image, fit_image_box, load_local_image,
};
use crate::core::reader_math_visual::layout_math_scene;
use crate::core::reader_pdf_ser::{
    encode_pdf_image, push_i32, push_math_vector_ops, push_mermaid_vector_ops, push_nums,
    push_pdf_escaped, push_rect_op, push_seg, push_usize, push_vec_text, serialize_pdf,
    truncate_chars, wrap_text, Bookmark, PdfImage,
};

const PAGE_W: i32 = 612;
const PAGE_H: i32 = 792;
const MARGIN: i32 = 54;
const CONTENT_W: i32 = PAGE_W - MARGIN * 2;
const MAX_BLOCK_DEPTH: u8 = 8;
const MAX_PDF_IMAGE_DIM: u32 = 960;
const MAX_PDF_IMAGES: usize = 64;
const MAX_PDF_IMAGE_BYTES: usize = 16 * 1024 * 1024;
const MAX_PDF_IMG_H_PT: i32 = 340;

#[derive(Clone, Copy)]
enum PdfFont {
    Regular,
    Bold,
    Italic,
    Mono,
}

impl PdfFont {
    fn tag(self) -> &'static str {
        match self {
            Self::Regular => "/F1",
            Self::Bold => "/F2",
            Self::Italic => "/F3",
            Self::Mono => "/F4",
        }
    }

    fn avg_char_pt(self, size: i32) -> i32 {
        let pct = match self {
            Self::Mono => 60,
            Self::Bold => 56,
            Self::Regular | Self::Italic => 52,
        };
        ((size * pct) / 100).max(4)
    }
}

#[derive(Clone, Copy)]
struct TextStyle {
    font: PdfFont,
    size: i32,
    leading: i32,
    gray: &'static str,
}

impl TextStyle {
    const fn new(font: PdfFont, size: i32, leading: i32, gray: &'static str) -> Self {
        Self {
            font,
            size,
            leading,
            gray,
        }
    }
}

struct PdfBuilder<'a> {
    pages: Vec<String>,
    cur: String,
    y: i32,
    outlines: Vec<Bookmark>,
    images: Vec<PdfImage>,
    image_bytes: usize,
    doc_path: Option<&'a str>,
}

impl<'a> PdfBuilder<'a> {
    fn new(doc_path: Option<&'a str>) -> Self {
        Self {
            pages: Vec::new(),
            cur: String::with_capacity(2048),
            y: PAGE_H - MARGIN,
            outlines: Vec::new(),
            images: Vec::new(),
            image_bytes: 0,
            doc_path,
        }
    }

    fn new_page(&mut self) {
        self.pages.push(std::mem::take(&mut self.cur));
        self.y = PAGE_H - MARGIN;
    }

    fn ensure_space(&mut self, needed_pt: i32) {
        if self.y - needed_pt < MARGIN {
            self.new_page();
        }
    }

    fn push_text(&mut self, x: i32, y: i32, font: PdfFont, size: i32, gray: &str, text: &str) {
        push_vec_text(&mut self.cur, x, y, font.tag(), size, gray, text);
    }

    fn push_rect(&mut self, x: i32, y: i32, w: i32, h: i32, gray: &str) {
        push_rect_op(&mut self.cur, x, y, w, h, gray, None);
    }

    fn push_line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, width: &str, gray: &str) {
        push_seg(&mut self.cur, x1, y1, x2, y2, width, gray);
    }

    #[inline(never)]
    fn render_wrapped(&mut self, text: &str, x: i32, max_w: i32, style: TextStyle) {
        let chars_per_line = (max_w / style.font.avg_char_pt(style.size)).max(8) as usize;
        for line in wrap_text(text, chars_per_line) {
            self.ensure_space(style.leading);
            let baseline = self.y - style.size;
            self.push_text(x, baseline, style.font, style.size, style.gray, &line);
            self.y -= style.leading;
        }
    }

    fn render_blocks(&mut self, blocks: &[DocBlock], indent: i32, depth: u8) {
        if depth > MAX_BLOCK_DEPTH {
            return;
        }
        for block in blocks {
            self.render_block(block, indent, depth);
        }
    }

    #[inline(never)]
    fn render_block(&mut self, block: &DocBlock, indent: i32, depth: u8) {
        let x = MARGIN + indent;
        let max_w = (CONTENT_W - indent).max(120);
        match block {
            DocBlock::Heading { level, spans, .. } => {
                let (size, gap) = match level {
                    1 => (20, 12),
                    2 => (16, 10),
                    3 => (13, 8),
                    4 => (12, 6),
                    _ => (11, 5),
                };
                let leading = size + 6;
                if self.y < PAGE_H - MARGIN {
                    self.y = (self.y - gap).max(MARGIN);
                }
                self.ensure_space(leading + 4);
                let title = spans_to_plain(spans);
                self.outlines.push(Bookmark {
                    title: title.clone(),
                    page_idx: self.pages.len(),
                    y_pt: self.y,
                });
                self.render_wrapped(
                    &title,
                    x,
                    max_w,
                    TextStyle::new(PdfFont::Bold, size, leading, "0.08"),
                );
                if *level <= 2 {
                    self.push_line(x, self.y + 2, x + max_w, self.y + 2, "0.6", "0.82");
                    self.y -= 4;
                }
                self.y -= 4;
            }
            DocBlock::Paragraph { spans, .. } => {
                if let Some((alt, url)) = extract_standalone_image(spans) {
                    if let Ok(img) = load_local_image(self.doc_path, url) {
                        let cap = (!alt.trim().is_empty()).then_some(alt);
                        if self.embed_rgba(&img, x, max_w, MAX_PDF_IMG_H_PT, cap) {
                            return;
                        }
                    }
                }
                let text = spans_to_plain(spans);
                if !text.is_empty() {
                    let font = uniform_span_font(spans);
                    self.render_wrapped(&text, x, max_w, TextStyle::new(font, 10, 14, "0.12"));
                }
                self.y -= 5;
            }
            DocBlock::CodeBlock { lang, code, .. } => self.render_shaded_mono(lang, code, x, max_w),
            DocBlock::MathBlock {
                latex, fallback, ..
            } => {
                let src = if latex.trim().is_empty() {
                    fallback.as_str()
                } else {
                    latex.as_str()
                };
                if !latex.trim().is_empty() {
                    let scene = layout_math_scene(latex);
                    if scene.width > 0
                        && scene.height > 0
                        && (!scene.runs.is_empty() || !scene.segs.is_empty())
                    {
                        let (bw, bh) =
                            fit_image_box(scene.width, scene.height, max_w.max(64) as u32, 220);
                        let (dw, dh) = ((bw as i32).max(1), (bh as i32).max(1));
                        self.ensure_space(dh + 10);
                        push_math_vector_ops(&mut self.cur, &scene, src, x, self.y, dw, dh);
                        self.y -= dh + 8;
                        return;
                    }
                }
                self.render_shaded_mono("math", src, x, max_w);
            }
            DocBlock::BlockQuote { blocks, .. } => {
                self.render_accent_box(None, blocks, x, indent + 14, depth + 1);
            }
            DocBlock::Alert { kind, blocks, .. } => {
                if let Some(scene) = parse_mermaid_alert_scene(blocks) {
                    if scene.width > 0 && scene.height > 0 && !scene.boxes.is_empty() {
                        let (bw, bh) = fit_image_box(
                            scene.width,
                            scene.height,
                            max_w.max(64) as u32,
                            MAX_PDF_IMG_H_PT as u32,
                        );
                        let (dw, dh) = ((bw as i32).max(1), (bh as i32).max(1));
                        self.ensure_space(dh + 10);
                        push_mermaid_vector_ops(&mut self.cur, &scene, x, self.y, dw, dh);
                        self.y -= dh + 8;
                        return;
                    }
                }
                self.render_accent_box(Some(kind.label()), blocks, x, indent + 14, depth + 1);
            }
            DocBlock::List { items } => {
                for item in items {
                    let sub = i32::from(item.depth.min(6)) * 14;
                    let mut line = String::new();
                    if let Some(done) = item.task {
                        line.push_str(if done { "[x] " } else { "[ ] " });
                    } else if item.ordered {
                        push_usize(&mut line, item.index as usize);
                        line.push_str(". ");
                    } else {
                        line.push_str("* ");
                    }
                    line.push_str(&spans_to_plain(&item.spans));
                    self.render_wrapped(
                        &line,
                        x + sub,
                        (max_w - sub).max(100),
                        TextStyle::new(PdfFont::Regular, 10, 14, "0.12"),
                    );
                }
                self.y -= 5;
            }
            DocBlock::Table { headers, rows, .. } => self.render_table(headers, rows, x, max_w),
            DocBlock::ThematicBreak => {
                self.ensure_space(14);
                self.y -= 4;
                self.push_line(x, self.y, x + max_w, self.y, "0.8", "0.75");
                self.y -= 10;
            }
            DocBlock::Frontmatter { entries } if !entries.is_empty() => {
                let mut buf = String::new();
                for (k, v) in entries {
                    buf.push_str(k);
                    buf.push_str(": ");
                    buf.push_str(v);
                    buf.push('\n');
                }
                self.render_shaded_mono("frontmatter", &buf, x, max_w);
            }
            DocBlock::Frontmatter { .. } => {}
            DocBlock::Badge { label, detail, .. } => {
                let mut text = String::from("[");
                text.push_str(label);
                text.push_str("] ");
                text.push_str(detail);
                self.render_wrapped(
                    &text,
                    x,
                    max_w,
                    TextStyle::new(PdfFont::Bold, 9, 13, "0.25"),
                );
                self.y -= 4;
            }
            DocBlock::LogLine { level, text, .. } => {
                let mut line = String::from("[");
                line.push_str(level);
                line.push_str("] ");
                line.push_str(text);
                self.render_wrapped(
                    &line,
                    x,
                    max_w,
                    TextStyle::new(PdfFont::Mono, 8, 11, "0.15"),
                );
            }
            DocBlock::DiffLine { text, .. } => {
                self.render_wrapped(text, x, max_w, TextStyle::new(PdfFont::Mono, 8, 11, "0.15"));
            }
        }
    }

    fn render_accent_box(
        &mut self,
        label: Option<&str>,
        blocks: &[DocBlock],
        bar_x: i32,
        child_indent: i32,
        depth: u8,
    ) {
        self.ensure_space(24);
        let start_page = self.pages.len();
        let start_y = self.y;
        if let Some(tag) = label {
            self.render_wrapped(
                tag,
                MARGIN + child_indent,
                200,
                TextStyle::new(PdfFont::Bold, 9, 13, "0.2"),
            );
        }
        self.render_blocks(blocks, child_indent, depth);
        if self.pages.len() == start_page && start_y > self.y + 2 {
            self.push_line(bar_x + 3, start_y, bar_x + 3, self.y + 4, "2.0", "0.55");
        }
        self.y -= 4;
    }

    #[inline(never)]
    fn render_shaded_mono(&mut self, label: &str, code: &str, x: i32, max_w: i32) {
        let (size, leading, pad) = (9, 12, 6);
        let chars = ((max_w - pad * 2) / PdfFont::Mono.avg_char_pt(size)).max(12) as usize;
        let mut lines = Vec::new();
        for raw in code.lines() {
            let wrapped = wrap_text(raw, chars);
            if wrapped.is_empty() {
                lines.push(String::new());
            } else {
                lines.extend(wrapped);
            }
        }
        if lines.is_empty() {
            lines.push(String::new());
        }
        if !label.is_empty() {
            self.ensure_space(leading + pad * 2 + 11);
            self.push_text(x, self.y - 8, PdfFont::Bold, 8, "0.45", label);
            self.y -= 11;
        }
        let mut idx = 0;
        while idx < lines.len() {
            self.ensure_space(leading + pad * 2);
            let avail = ((self.y - MARGIN - pad * 2) / leading).max(1) as usize;
            let take = (lines.len() - idx).min(avail);
            let box_h = (take as i32) * leading + pad * 2;
            let bottom = self.y - box_h;
            self.push_rect(x, bottom, max_w, box_h, "0.95");
            self.push_line(x, self.y, x + max_w, self.y, "0.4", "0.85");
            self.push_line(x, bottom, x + max_w, bottom, "0.4", "0.85");
            let mut ty = self.y - pad - size;
            for line in &lines[idx..idx + take] {
                self.push_text(x + pad, ty, PdfFont::Mono, size, "0.12", line);
                ty -= leading;
            }
            self.y = bottom - 6;
            idx += take;
            if idx < lines.len() {
                self.new_page();
            }
        }
    }

    #[inline(never)]
    fn render_table(
        &mut self,
        headers: &[Vec<DocSpan>],
        rows: &[Vec<Vec<DocSpan>>],
        x: i32,
        max_w: i32,
    ) {
        let cols = headers
            .len()
            .max(rows.first().map_or(0, Vec::len))
            .clamp(1, 12);
        let col_w = (max_w / cols as i32).max(36);
        let row_h = 16;
        let max_chars = ((col_w - 8) / PdfFont::Regular.avg_char_pt(9)).max(4) as usize;
        let total_w = col_w * cols as i32;

        let draw_row = |b: &mut PdfBuilder, cells: &[Vec<DocSpan>], header: bool| {
            b.ensure_space(row_h + 2);
            let bottom = b.y - row_h;
            if header {
                b.push_rect(x, bottom, total_w, row_h, "0.92");
            }
            b.push_line(x, b.y, x + total_w, b.y, "0.4", "0.78");
            b.push_line(x, bottom, x + total_w, bottom, "0.4", "0.78");
            for c in 0..=cols {
                let cx = x + c as i32 * col_w;
                b.push_line(cx, b.y, cx, bottom, "0.4", "0.78");
            }
            let font = if header {
                PdfFont::Bold
            } else {
                PdfFont::Regular
            };
            for (c, cell) in cells.iter().take(cols).enumerate() {
                let clipped = truncate_chars(&spans_to_plain(cell), max_chars);
                b.push_text(
                    x + c as i32 * col_w + 4,
                    bottom + 4,
                    font,
                    9,
                    "0.12",
                    &clipped,
                );
            }
            b.y = bottom;
        };
        if !headers.is_empty() {
            draw_row(self, headers, true);
        }
        for row in rows {
            draw_row(self, row, false);
        }
        self.y -= 8;
    }

    fn finish(mut self, title: &str) -> Vec<u8> {
        self.pages.push(std::mem::take(&mut self.cur));
        let total = self.pages.len();
        for (i, page) in self.pages.iter_mut().enumerate() {
            let mut footer = String::from("Page ");
            push_usize(&mut footer, i + 1);
            footer.push_str(" / ");
            push_usize(&mut footer, total);
            page.push_str("0.50 g BT /F1 8 Tf ");
            push_i32(page, PAGE_W - MARGIN - 52);
            page.push_str(" 28 Td (");
            push_pdf_escaped(page, &footer);
            page.push_str(") Tj ET\n");
        }
        serialize_pdf(&self.pages, &self.outlines, &self.images, title)
    }

    #[inline(never)]
    fn embed_rgba(
        &mut self,
        img: &DecodedImage,
        x: i32,
        max_w: i32,
        max_h: i32,
        caption: Option<&str>,
    ) -> bool {
        if img.width == 0 || img.height == 0 || self.images.len() >= MAX_PDF_IMAGES {
            return false;
        }
        let encoded = if img.width > MAX_PDF_IMAGE_DIM || img.height > MAX_PDF_IMAGE_DIM {
            encode_pdf_image(&downscale_rgba(img, MAX_PDF_IMAGE_DIM, MAX_PDF_IMAGE_DIM))
        } else {
            encode_pdf_image(img)
        };
        if self.image_bytes.saturating_add(encoded.data.len()) > MAX_PDF_IMAGE_BYTES {
            return false;
        }
        let (bw, bh) = fit_image_box(
            encoded.width,
            encoded.height,
            max_w.max(32) as u32,
            max_h.max(32) as u32,
        );
        let draw_w = (bw as i32).max(1);
        let draw_h = (bh as i32).max(1);
        let cap_h = if caption.is_some() { 16 } else { 0 };
        self.ensure_space(draw_h + cap_h + 8);
        self.image_bytes += encoded.data.len();
        self.images.push(encoded);
        let idx = self.images.len();
        let bottom_y = self.y - draw_h;
        self.cur.push('q');
        push_nums(
            &mut self.cur,
            &[draw_w, 0, 0, draw_h, x, bottom_y],
            " cm /Im",
        );
        push_usize(&mut self.cur, idx);
        self.cur.push_str(" Do Q\n");
        self.y = bottom_y - 4;
        if let Some(cap) = caption {
            self.render_wrapped(
                cap,
                x,
                max_w,
                TextStyle::new(PdfFont::Italic, 9, 12, "0.35"),
            );
        }
        self.y -= 4;
        true
    }
}

/// Exports a parsed NoteZero `Document` into a standalone PDF 1.4 byte vector.
#[inline(never)]
pub fn export_pdf(doc: &Document, title: &str) -> Vec<u8> {
    export_pdf_with_base(doc, title, None)
}

/// Exports a parsed NoteZero `Document` into a standalone PDF 1.4 byte vector, resolving relative
/// local PNG/BMP images safely against `doc_path` when present.
#[inline(never)]
pub fn export_pdf_with_base(doc: &Document, title: &str, doc_path: Option<&str>) -> Vec<u8> {
    let mut builder = PdfBuilder::new(doc_path);
    builder.render_blocks(&doc.blocks, 0, 0);
    builder.finish(title)
}

fn uniform_span_font(spans: &[DocSpan]) -> PdfFont {
    if !spans.is_empty() && spans.iter().all(|s| s.style.code) {
        PdfFont::Mono
    } else if !spans.is_empty() && spans.iter().all(|s| s.style.bold) {
        PdfFont::Bold
    } else if !spans.is_empty() && spans.iter().all(|s| s.style.italic) {
        PdfFont::Italic
    } else {
        PdfFont::Regular
    }
}

fn spans_to_plain(spans: &[DocSpan]) -> String {
    let mut out = String::new();
    for sp in spans {
        out.push_str(&sp.text);
    }
    out
}
