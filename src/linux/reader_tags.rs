//! Rich GtkTextTag Markdown/universal document renderer for Linux GTK 3 Reader Mode.

use std::ffi::c_int;

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::reader::{AlertKind, DiffLineKind, DocBlock, DocSpan, Document};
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

use crate::linux::gtk_ffi::{cstr, GtkLib, GtkTextBuffer, GtkTextIter};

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
    if !has("h1") {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("h1").as_ptr(),
            cstr("scale").as_ptr(),
            1.65_f64,
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    if !has("h2") {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("h2").as_ptr(),
            cstr("scale").as_ptr(),
            1.35_f64,
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
    }
    if !has("h3") {
        (gtk.gtk_text_buffer_create_tag)(
            buf,
            cstr("h3").as_ptr(),
            cstr("scale").as_ptr(),
            1.15_f64,
            cstr("weight").as_ptr(),
            PANGO_WEIGHT_BOLD,
            null,
        );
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
}

/// Renders a parsed `Document` into `rdr_buf` with rich GTK text tags.
pub(crate) unsafe fn render_document_rich(
    gtk: &GtkLib,
    rdr_buf: GtkTextBuffer,
    doc: &Document,
    theme: ThemeMode,
) {
    ensure_reader_tags(gtk, rdr_buf, theme);
    gtk.write_buffer(rdr_buf, "");
    let segments = build_styled_segments(&doc.blocks);
    for (text, tags) in segments {
        if text.is_empty() {
            continue;
        }
        let start_off = (gtk.gtk_text_buffer_get_char_count)(rdr_buf);
        let mut end = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut end);
        (gtk.gtk_text_buffer_insert)(rdr_buf, &mut end, text.as_ptr().cast(), text.len() as c_int);
        if !tags.is_empty() {
            let mut s_it = GtkTextIter::zeroed();
            let mut e_it = GtkTextIter::zeroed();
            (gtk.gtk_text_buffer_get_iter_at_offset)(rdr_buf, &mut s_it, start_off);
            (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut e_it);
            for tag in tags {
                let t = cstr(tag);
                (gtk.gtk_text_buffer_apply_tag_by_name)(rdr_buf, t.as_ptr(), &s_it, &e_it);
            }
        }
    }
}

fn push_spans(
    spans: &[DocSpan],
    extra: Option<&'static str>,
    out: &mut Vec<(String, Vec<&'static str>)>,
) {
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
        if sp.style.link.is_some() {
            tags.push("link");
        }
        out.push((sp.text.clone(), tags));
    }
}

/// Pure-Rust styled segment builder (unit-testable without a GTK display).
pub(crate) fn build_styled_segments(blocks: &[DocBlock]) -> Vec<(String, Vec<&'static str>)> {
    let mut out: Vec<(String, Vec<&'static str>)> = Vec::new();
    for blk in blocks {
        match blk {
            DocBlock::Heading { level, spans, .. } => {
                let tag = match *level {
                    1 => "h1",
                    2 => "h2",
                    _ => "h3",
                };
                push_spans(spans, Some(tag), &mut out);
                out.push(("\n\n".to_owned(), Vec::new()));
            }
            DocBlock::Paragraph { spans, .. } => {
                push_spans(spans, None, &mut out);
                out.push(("\n\n".to_owned(), Vec::new()));
            }
            DocBlock::CodeBlock { lang, code, .. } => {
                if !lang.is_empty() {
                    out.push((format!("[{lang}]\n"), vec!["quote"]));
                }
                out.push((format!("{code}\n"), vec!["code_block"]));
            }
            DocBlock::BlockQuote { blocks: inner, .. } => {
                for (t, mut tags) in build_styled_segments(inner) {
                    tags.push("quote");
                    out.push((format!("│ {t}"), tags));
                }
            }
            DocBlock::Alert {
                kind,
                blocks: inner,
                ..
            } => {
                let label = match kind {
                    AlertKind::Note => "NOTE",
                    AlertKind::Tip => "TIP",
                    AlertKind::Important => "IMPORTANT",
                    AlertKind::Warning => "WARNING",
                    AlertKind::Caution => "CAUTION",
                };
                out.push((format!("▸ {label}\n"), vec!["alert"]));
                out.extend(build_styled_segments(inner));
            }
            DocBlock::List { items } => {
                for item in items {
                    let indent = "  ".repeat(item.depth as usize);
                    let bullet = match item.task {
                        Some(true) => "☑ ".to_owned(),
                        Some(false) => "☐ ".to_owned(),
                        None if item.ordered => format!("{}. ", item.index),
                        None => "• ".to_owned(),
                    };
                    out.push((format!("{indent}{bullet}"), Vec::new()));
                    push_spans(&item.spans, None, &mut out);
                    out.push(("\n".to_owned(), Vec::new()));
                }
                out.push(("\n".to_owned(), Vec::new()));
            }
            DocBlock::Table { headers, rows, .. } => {
                for (i, h) in headers.iter().enumerate() {
                    if i > 0 {
                        out.push(("  |  ".to_owned(), vec!["quote"]));
                    }
                    push_spans(h, Some("bold"), &mut out);
                }
                out.push((
                    "\n────────────────────────────────────────\n".to_owned(),
                    vec!["quote"],
                ));
                for row in rows {
                    for (i, cell) in row.iter().enumerate() {
                        if i > 0 {
                            out.push(("  |  ".to_owned(), vec!["quote"]));
                        }
                        push_spans(cell, None, &mut out);
                    }
                    out.push(("\n".to_owned(), Vec::new()));
                }
                out.push(("\n".to_owned(), Vec::new()));
            }
            DocBlock::Frontmatter { entries } => {
                for (k, v) in entries {
                    out.push((format!("{k}: "), vec!["bold"]));
                    out.push((format!("{v}\n"), vec!["quote"]));
                }
                out.push(("\n".to_owned(), Vec::new()));
            }
            DocBlock::ThematicBreak => {
                out.push((
                    "────────────────────────────────────────\n\n".to_owned(),
                    vec!["quote"],
                ));
            }
            DocBlock::Badge { label, ok, detail } => {
                let icon = if *ok { "✓" } else { "!" };
                out.push((format!("{icon} {label}: "), vec!["bold"]));
                out.push((format!("{detail}\n"), vec!["quote"]));
            }
            DocBlock::DiffLine { kind, text, .. } => {
                let (prefix, tag) = match kind {
                    DiffLineKind::Added => ("+", "diff_add"),
                    DiffLineKind::Removed => ("-", "diff_del"),
                    DiffLineKind::Hunk => ("@@", "diff_hunk"),
                    DiffLineKind::Header => ("===", "diff_hunk"),
                    DiffLineKind::Context => (" ", "code_block"),
                };
                out.push((format!("{prefix} {text}\n"), vec![tag]));
            }
            DocBlock::LogLine { level, text, .. } => {
                let lvl = level.as_str();
                let tag = if lvl.eq_ignore_ascii_case("ERROR")
                    || lvl.eq_ignore_ascii_case("FATAL")
                    || lvl.eq_ignore_ascii_case("CRIT")
                {
                    "diff_del"
                } else if lvl.eq_ignore_ascii_case("WARN") || lvl.eq_ignore_ascii_case("WARNING") {
                    "log_warn"
                } else {
                    "code_block"
                };
                out.push((format!("{text}\n"), vec![tag]));
            }
        }
    }
    out
}
