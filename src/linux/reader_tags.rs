//! Rich GtkTextTag Markdown/universal document renderer for Linux GTK 3 Reader Mode.

use std::ffi::c_int;

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::mermaid_svg::{parse_mermaid_alert_scene, MermaidScene};
use notezero::core::reader::{footnote_anchor_id, DocBlock, DocSpan, Document};
use notezero::core::reader_math_visual::{layout_math_scene, MathScene};
use notezero::core::settings::ThemeMode;

/// Builds the GTK 3 CSS stylesheet for the active `ThemeMode` and zoom percentage.
pub(crate) fn build_css(theme: ThemeMode, zoom_pct: i32) -> String {
    let p = match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    };
    let font_px = ((14 * zoom_pct.clamp(50, 300)) / 100).max(8);
    format!(
        "window, box, notebook, headerbar {{ background-color: {mica}; color: {fg}; }}\n\
         textview, textview text {{ background-color: {canvas}; color: {fg}; font-size: {font_px}px; }}\n\
         headerbar button, box button {{ background: {surface}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 10px; }}\n\
         headerbar button:hover, box button:hover {{ background: {hover}; }}\n\
         notebook header {{ background-color: {mica}; border-bottom: 1px solid {border}; }}\n\
         notebook tab {{ padding: 6px 12px; color: {muted}; }}\n\
         notebook tab:checked {{ background-color: {canvas}; color: {fg}; border-bottom: 2px solid {accent}; }}\n\
         entry {{ background-color: {canvas}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 8px; }}\n",
        mica = p.mica_base.to_css_hex(),
        canvas = p.canvas_bg.to_css_hex(),
        surface = p.pane_bg.to_css_hex(),
        hover = p.hover_bg.to_css_hex(),
        border = p.control_stroke.to_css_hex(),
        fg = p.text_primary.to_css_hex(),
        muted = p.text_secondary.to_css_hex(),
        accent = p.accent.to_css_hex(),
    )
}

use crate::linux::gtk_ffi::{cstr, GtkLib, GtkTextBuffer};

const PANGO_WEIGHT_BOLD: c_int = 700;
const PANGO_STYLE_ITALIC: c_int = 2;
const PANGO_UNDERLINE_SINGLE: c_int = 1;

/// Ensures all rich-text `GtkTextTag`s exist on `buf`'s tag table for the active theme.
pub(crate) unsafe fn ensure_reader_tags(gtk: &GtkLib, buf: GtkTextBuffer, theme: ThemeMode) {
    let table = (gtk.gtk_text_buffer_get_tag_table)(buf);
    if table.is_null() {
        return;
    }
    let p = match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    };
    let null: *const std::ffi::c_char = std::ptr::null();

    let has = |name: &str| -> bool {
        let cname = cstr(name);
        !(gtk.gtk_text_tag_table_lookup)(table, cname.as_ptr()).is_null()
    };
    for (name, scale) in [("h1", 1.65_f64), ("h2", 1.35_f64), ("h3", 1.15_f64)] {
        if !has(name) {
            (gtk.gtk_text_buffer_create_tag)(
                buf,
                cstr(name).as_ptr(),
                cstr("scale").as_ptr(),
                scale,
                cstr("weight").as_ptr(),
                PANGO_WEIGHT_BOLD,
                null,
            );
        }
    }
    if !has("bold") {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("bold").as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    if !has("italic") {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("italic").as_ptr(),
            cstr("style").as_ptr(),
            PANGO_STYLE_ITALIC,
            null,
        );
    }
    if !has("strike") {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("strike").as_ptr(),
            cstr("strikethrough").as_ptr(),
            1 as c_int,
            null,
        );
    }
    if !has("code") {
        let bg = cstr(&p.code_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("code").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("background").as_ptr(),
            bg.as_ptr(),
            null,
        );
    }
    if !has("code_block") {
        let bg = cstr(&p.code_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("code_block").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("paragraph-background").as_ptr(),
            bg.as_ptr(),
            null,
        );
    }
    if !has("link") {
        let fg = cstr(&p.accent.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("link").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("underline").as_ptr(),
            PANGO_UNDERLINE_SINGLE,
            null,
        );
    }
    if !has("quote") {
        let fg = cstr(&p.text_secondary.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("quote").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("style").as_ptr(),
            PANGO_STYLE_ITALIC,
            null,
        );
    }
    if !has("alert") {
        let fg = cstr(&p.accent.to_css_hex());
        let bg = cstr(&p.pane_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("alert").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("paragraph-background").as_ptr(),
            bg.as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    if !has("diff_add") {
        let fg = cstr(&p.pill_ok_fg.to_css_hex());
        let bg = cstr(&p.diff_add_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("diff_add").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("paragraph-background").as_ptr(),
            bg.as_ptr(),
            null,
        );
    }
    if !has("diff_del") {
        let fg = cstr(&p.pill_err_fg.to_css_hex());
        let bg = cstr(&p.diff_del_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("diff_del").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("paragraph-background").as_ptr(),
            bg.as_ptr(),
            null,
        );
    }
    if !has("diff_hunk") {
        let fg = cstr(&p.accent.to_css_hex());
        let bg = cstr(&p.pane_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("diff_hunk").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("paragraph-background").as_ptr(),
            bg.as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    crate::linux::inline_diff_gtk::ensure_inline_diff_tags(gtk, buf, theme);
    if !has("log_warn") {
        let fg = cstr(&p.pill_warn_fg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("log_warn").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    if !has("secret") {
        let fg = cstr(&p.pill_warn_fg.to_css_hex());
        let bg = cstr(&p.pill_warn_bg.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("secret").as_ptr(),
            cstr("family").as_ptr(),
            cstr("monospace").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("background").as_ptr(),
            bg.as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    if !has("task") {
        let fg = cstr(&p.accent.to_css_hex());
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("task").as_ptr(),
            cstr("foreground").as_ptr(),
            fg.as_ptr(),
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
}

/// Interactive hit target recorded in GtkTextBuffer character coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinuxHitKind {
    Link { url: String, safe: bool },
    TaskCheckbox { line_1based: usize },
    SecretPill { id: usize, raw: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxReaderHit {
    pub(crate) start_char: usize,
    pub(crate) end_char: usize,
    pub(crate) kind: LinuxHitKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxHeadingAnchor {
    pub(crate) title: String,
    pub(crate) source_line: usize,
    pub(crate) rdr_char_offset: usize,
}

struct SegmentBuilder<'a> {
    out: Vec<(String, Vec<&'static str>)>,
    images: Vec<(usize, String, String)>,
    mermaids: Vec<(usize, MermaidScene)>,
    maths: Vec<(usize, MathScene)>,
    hits: Vec<LinuxReaderHit>,
    headings: Vec<LinuxHeadingAnchor>,
    char_pos: usize,
    next_secret_id: usize,
    revealed_secrets: &'a [usize],
}

impl<'a> SegmentBuilder<'a> {
    fn push(&mut self, text: String, tags: Vec<&'static str>) -> (usize, usize) {
        let start = self.char_pos;
        let len = text.chars().count();
        self.char_pos += len;
        self.out.push((text, tags));
        (start, self.char_pos)
    }

    fn push_spans(&mut self, spans: &[DocSpan], extra: Option<&'static str>) {
        for sp in spans {
            let mut tags = Vec::new();
            if let Some(ex) = extra {
                tags.push(ex);
            }
            if sp.style.bold {
                tags.push("bold");
            }
            if sp.style.italic {
                tags.push("italic");
            }
            if sp.style.strike {
                tags.push("strike");
            }
            if sp.style.code {
                tags.push("code");
            }
            if let Some(raw) = &sp.style.secret_raw {
                let id = self.next_secret_id;
                self.next_secret_id += 1;
                tags.push("secret");
                let display = if self.revealed_secrets.contains(&id) {
                    raw.clone()
                } else {
                    sp.text.clone()
                };
                let (s, e) = self.push(display, tags);
                self.hits.push(LinuxReaderHit {
                    start_char: s,
                    end_char: e,
                    kind: LinuxHitKind::SecretPill {
                        id,
                        raw: raw.clone(),
                    },
                });
                continue;
            }
            if let Some(url) = &sp.style.link {
                if sp.style.is_image {
                    tags.push("quote");
                    self.push(sp.text.clone(), tags);
                    continue;
                }
                tags.push("link");
                let (s, e) = self.push(sp.text.clone(), tags);
                self.hits.push(LinuxReaderHit {
                    start_char: s,
                    end_char: e,
                    kind: LinuxHitKind::Link {
                        url: url.clone(),
                        safe: sp.style.link_safe,
                    },
                });
                continue;
            }
            self.push(sp.text.clone(), tags);
        }
    }

    fn push_blocks(&mut self, blocks: &[DocBlock], extra_tag: Option<&'static str>) {
        let diff_spans = crate::linux::inline_diff_gtk::compute_diff_inline_spans(blocks);
        for (block_idx, blk) in blocks.iter().enumerate() {
            match blk {
                DocBlock::Heading {
                    level,
                    source_line,
                    spans,
                } => {
                    let rdr_char_offset = self.char_pos;
                    let title: String = spans.iter().map(|s| s.text.as_str()).collect();
                    self.headings.push(LinuxHeadingAnchor {
                        title,
                        source_line: (*source_line).max(1),
                        rdr_char_offset,
                    });
                    let tag = match *level {
                        1 => "h1",
                        2 => "h2",
                        _ => "h3",
                    };
                    self.push_spans(spans, Some(extra_tag.unwrap_or(tag)));
                    self.push("\n\n".to_owned(), Vec::new());
                }
                DocBlock::Paragraph { spans, .. } => {
                    let start = self.out.len();
                    self.push_spans(spans, extra_tag);
                    if let Some((a, u)) =
                        notezero::core::reader_image::extract_standalone_image(spans)
                    {
                        if let Some(i) = self.out[start..]
                            .iter()
                            .position(|s| s.0 == "[img]" || s.0.starts_with("[img: "))
                        {
                            self.images.push((start + i, a.to_owned(), u.to_owned()));
                        }
                    }
                    self.push("\n\n".to_owned(), Vec::new());
                }
                DocBlock::CodeBlock { lang, code, .. } => {
                    if !lang.is_empty() {
                        self.push(format!("[{lang}]\n"), vec!["quote"]);
                    }
                    self.push(format!("{code}\n"), vec!["code_block"]);
                }
                DocBlock::BlockQuote { blocks: inner, .. } => {
                    self.push("│ ".to_owned(), vec!["quote"]);
                    self.push_blocks(inner, Some("quote"));
                }
                DocBlock::Alert {
                    kind,
                    blocks: inner,
                    ..
                } => {
                    if let Some(scene) = parse_mermaid_alert_scene(inner) {
                        let idx = self.out.len();
                        let label = format!("[mermaid: {}]\n\n", scene.title);
                        self.push(label, vec!["quote"]);
                        self.mermaids.push((idx, scene));
                    } else {
                        self.push(format!("▸ {}\n", kind.label()), vec!["alert"]);
                        self.push_blocks(inner, None);
                    }
                }
                DocBlock::List { items } => {
                    for item in items {
                        if let Some(fn_id) = footnote_anchor_id(item) {
                            self.headings.push(LinuxHeadingAnchor {
                                title: fn_id,
                                source_line: item.source_line.max(1),
                                rdr_char_offset: self.char_pos,
                            });
                        }
                        let indent = "  ".repeat(item.depth as usize);
                        if !indent.is_empty() {
                            self.push(indent, Vec::new());
                        }
                        match item.task {
                            Some(done) => {
                                let glyph = if done { "☑ " } else { "☐ " };
                                let (s, e) = self.push(glyph.to_owned(), vec!["task"]);
                                if item.source_line > 0 {
                                    self.hits.push(LinuxReaderHit {
                                        start_char: s,
                                        end_char: e,
                                        kind: LinuxHitKind::TaskCheckbox {
                                            line_1based: item.source_line,
                                        },
                                    });
                                }
                            }
                            None if item.ordered => {
                                self.push(format!("{}. ", item.index), Vec::new());
                            }
                            None => {
                                self.push("• ".to_owned(), Vec::new());
                            }
                        }
                        self.push_spans(&item.spans, extra_tag);
                        self.push("\n".to_owned(), Vec::new());
                    }
                    self.push("\n".to_owned(), Vec::new());
                }
                DocBlock::Table { headers, rows, .. } => {
                    for (i, h) in headers.iter().enumerate() {
                        if i > 0 {
                            self.push("  |  ".to_owned(), vec!["quote"]);
                        }
                        self.push_spans(h, Some("bold"));
                    }
                    self.push(
                        "\n────────────────────────────────────────\n".to_owned(),
                        vec!["quote"],
                    );
                    for row in rows {
                        for (i, cell) in row.iter().enumerate() {
                            if i > 0 {
                                self.push("  |  ".to_owned(), vec!["quote"]);
                            }
                            self.push_spans(cell, None);
                        }
                        self.push("\n".to_owned(), Vec::new());
                    }
                    self.push("\n".to_owned(), Vec::new());
                }
                DocBlock::Frontmatter { entries } => {
                    for (k, v) in entries {
                        self.push(format!("{k}: "), vec!["bold"]);
                        self.push(format!("{v}\n"), vec!["quote"]);
                    }
                    self.push("\n".to_owned(), Vec::new());
                }
                DocBlock::ThematicBreak => {
                    self.push(
                        "────────────────────────────────────────\n\n".to_owned(),
                        vec!["quote"],
                    );
                }
                DocBlock::MathBlock {
                    latex, fallback, ..
                } => {
                    let idx = self.out.len();
                    self.push(format!("{fallback}\n\n"), vec!["quote"]);
                    self.maths.push((idx, layout_math_scene(latex)));
                }
                DocBlock::Badge { label, ok, detail } => {
                    let icon = if *ok { "✓" } else { "!" };
                    self.push(format!("{icon} {label}: "), vec!["bold"]);
                    self.push(format!("{detail}\n"), vec!["quote"]);
                }
                DocBlock::DiffLine { kind, text, .. } => {
                    let inline = diff_spans.get(block_idx).and_then(|s| s.as_deref());
                    for (seg, tags) in
                        crate::linux::inline_diff_gtk::build_diff_line_segments(*kind, text, inline)
                    {
                        self.push(seg, tags);
                    }
                }
                DocBlock::LogLine { level, text, .. } => {
                    let lvl = level.as_str();
                    let tag = if lvl.eq_ignore_ascii_case("ERROR")
                        || lvl.eq_ignore_ascii_case("FATAL")
                        || lvl.eq_ignore_ascii_case("CRIT")
                    {
                        "diff_del"
                    } else if lvl.eq_ignore_ascii_case("WARN")
                        || lvl.eq_ignore_ascii_case("WARNING")
                    {
                        "log_warn"
                    } else {
                        "code_block"
                    };
                    self.push(format!("{text}\n"), vec![tag]);
                }
            }
        }
    }
}

pub(crate) struct StyledReaderOutput {
    pub(crate) segments: Vec<(String, Vec<&'static str>)>,
    pub(crate) hits: Vec<LinuxReaderHit>,
    pub(crate) headings: Vec<LinuxHeadingAnchor>,
    pub(crate) images: Vec<(usize, String, String)>,
    pub(crate) mermaids: Vec<(usize, MermaidScene)>,
    pub(crate) maths: Vec<(usize, MathScene)>,
}

/// Renders a parsed `Document` into `rdr_buf` with rich GTK text tags and returns
/// interactive hit targets in `GtkTextBuffer` character coordinates.
pub(crate) unsafe fn render_document_rich(
    gtk: &GtkLib,
    rdr_buf: GtkTextBuffer,
    doc: &Document,
    theme: ThemeMode,
    revealed_secrets: &[usize],
    doc_path: Option<&str>,
) -> (Vec<LinuxReaderHit>, Vec<LinuxHeadingAnchor>) {
    ensure_reader_tags(gtk, rdr_buf, theme);
    gtk.write_buffer(rdr_buf, "");
    let styled = build_styled_segments_with_hits(&doc.blocks, revealed_secrets);
    crate::linux::reader_image_gtk::insert_styled_segments_with_images(
        gtk, rdr_buf, styled, doc_path, theme,
    )
}

/// Pure-Rust styled segment + interactive hit + heading anchor builder (unit-testable without GTK).
pub(crate) fn build_styled_segments_with_hits(
    blocks: &[DocBlock],
    revealed_secrets: &[usize],
) -> StyledReaderOutput {
    let mut b = SegmentBuilder {
        out: Vec::new(),
        images: Vec::new(),
        mermaids: Vec::new(),
        maths: Vec::new(),
        hits: Vec::new(),
        headings: Vec::new(),
        char_pos: 0,
        next_secret_id: 0,
        revealed_secrets,
    };
    b.push_blocks(blocks, None);
    StyledReaderOutput {
        segments: b.out,
        hits: b.hits,
        headings: b.headings,
        images: b.images,
        mermaids: b.mermaids,
        maths: b.maths,
    }
}
