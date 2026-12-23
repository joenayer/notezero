//! XSS-safe standalone HTML5 exporter and Windows `CF_HTML` formatter for NoteZero `Document` AST.
//! All color values come exclusively from `crate::core::design_tokens::SemanticPalette`.

use crate::core::design_tokens::SemanticPalette;
use crate::core::mermaid_svg::{parse_mermaid_alert_scene, render_mermaid_svg};
use crate::core::reader::{
    footnote_anchor_id, spans_plain_text, AlertKind, Align, DiffLineKind, DocBlock, DocSpan,
    Document,
};
use crate::core::reader_html_rich::render_rich_blocks;
use crate::core::security::{escape_html, escape_html_attr, is_safe_link};
use crate::core::wikilinks::slugify_heading;
use std::fmt::Write as _;

/// Exports a parsed `Document` to a self-contained, XSS-safe HTML5 page using
/// NoteZero's `light_mica()` or `dark_mica()` semantic palette.
/// All text is HTML-escaped and all links are validated through `is_safe_link`.
pub fn export_html(doc: &Document, title: &str, dark: bool) -> String {
    let palette = if dark {
        SemanticPalette::dark_mica()
    } else {
        SemanticPalette::light_mica()
    };
    export_html_with_palette(doc, title, &palette)
}

/// Exports a parsed `Document` to a self-contained, XSS-safe HTML5 page using
/// an arbitrary `SemanticPalette` (Light Mica, Dark Mica, Warm Paper, or dynamic accent).
pub fn export_html_with_palette(doc: &Document, title: &str, palette: &SemanticPalette) -> String {
    let bg = palette.canvas_bg.to_css_hex();
    let fg = palette.text_primary.to_css_hex();
    let muted = palette.text_secondary.to_css_hex();
    let card = palette.pane_bg.to_css_hex();
    let callout_bg = palette.callout_bg.to_css_hex();
    let border = palette.divider.to_css_hex();
    let accent = palette.accent.to_css_hex();
    let code_bg = palette.code_bg.to_css_hex();
    let alert_note = palette.alert_note.to_css_hex();
    let alert_tip = palette.alert_tip.to_css_hex();
    let alert_important = palette.alert_important.to_css_hex();
    let alert_warning = palette.alert_warning.to_css_hex();
    let alert_caution = palette.alert_caution.to_css_hex();
    let badge_ok = palette.pill_ok_fg.to_css_hex();
    let badge_err = palette.pill_err_fg.to_css_hex();
    let diff_add = palette.diff_add_bg.to_css_hex();
    let diff_del = palette.diff_del_bg.to_css_hex();

    let mut out = String::with_capacity(4096);
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n");
    out.push_str(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline';\">\n",
    );
    out.push_str("<title>");
    out.push_str(&escape_html(title));
    out.push_str("</title>\n<style>\n");
    let _ = write!(out,
        "body{{margin:0;background:{bg};color:{fg};font:15px/1.6 'Segoe UI Variable Text','Segoe UI',system-ui,sans-serif;}}\n\
         main{{max-width:740px;margin:0 auto;padding:32px 24px 64px;}}\n\
         h1,h2,h3,h4,h5,h6{{line-height:1.3;margin:1.4em 0 0.5em;}}\n\
         h1,h2{{border-bottom:1px solid {border};padding-bottom:6px;}}\n\
         a{{color:{accent};text-decoration:none;}}a:hover{{text-decoration:underline;}}\n\
         code{{background:{code_bg};padding:2px 5px;border-radius:4px;font-family:'Cascadia Mono',Consolas,monospace;font-size:0.9em;}}\n\
         pre{{background:{code_bg};border:1px solid {border};border-radius:8px;padding:14px 16px;overflow-x:auto;}}\n\
         pre code{{background:none;padding:0;}}\n\
         blockquote{{margin:1em 0;padding:4px 16px;border-left:4px solid {border};color:{muted};}}\n\
         .alert{{margin:1em 0;padding:12px 16px;border-left:4px solid {alert_note};background:{callout_bg};border-radius:6px;}}\n\
         .alert-title{{font-weight:700;margin-bottom:4px;}}\n\
         .alert-note{{border-left-color:{alert_note};}}.alert-warning{{border-left-color:{alert_warning};}}.alert-caution{{border-left-color:{alert_caution};}}\n\
         .alert-tip{{border-left-color:{alert_tip};}}.alert-important{{border-left-color:{alert_important};}}\n\
         table{{border-collapse:collapse;width:100%;margin:1em 0;font-size:0.95em;}}\n\
         th,td{{border:1px solid {border};padding:6px 10px;}}\n\
         th{{background:{card};font-weight:600;}}\n\
         tr:nth-child(even) td{{background:{card};}}\n\
         .badge{{display:inline-block;padding:3px 10px;border-radius:999px;font-size:0.85em;font-weight:600;margin-bottom:12px;border:1px solid {border};}}\n\
         .badge-ok{{color:{badge_ok};}}.badge-err{{color:{badge_err};}}\n\
         .log-line,.diff-line{{font-family:'Cascadia Mono',Consolas,monospace;font-size:13.5px;white-space:pre-wrap;padding:1px 8px;}}\n\
         .diff-add{{background:{diff_add};}}.diff-del{{background:{diff_del};}}.diff-hunk{{color:{accent};font-weight:600;}}\n\
         .log-ERROR,.log-FATAL{{color:{alert_caution};}}.log-WARN{{color:{alert_warning};}}.log-INFO{{color:{accent};}}.log-DEBUG{{color:{muted};}}\n\
         hr{{border:none;border-top:1px solid {border};margin:24px 0;}}\n"
    );
    out.push_str("</style>\n</head>\n<body>\n<main>\n");
    render_blocks(&doc.blocks, palette, &mut out);
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

/// Exports a print-ready, self-contained HTML5 document with `@media print` styling,
/// zero external CDN dependencies, a non-empty fallback for `PlainText` documents, and an
/// automatic `window.print()` trigger on page load for native Print / Save as PDF workflows.
pub fn export_print_html(doc: &Document, title: &str, raw_fallback: &str) -> String {
    let palette = SemanticPalette::light_mica();
    export_print_html_with_palette(doc, title, raw_fallback, &palette)
}

/// Exports a print-ready HTML5 document using an explicit `SemanticPalette`.
pub fn export_print_html_with_palette(
    doc: &Document,
    title: &str,
    raw_fallback: &str,
    palette: &SemanticPalette,
) -> String {
    let mut html = export_html_with_palette(doc, title, palette);
    html = html.replacen(
        "content=\"default-src 'none'; style-src 'unsafe-inline';\"",
        "content=\"default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline';\"",
        1,
    );
    let bg = palette.canvas_bg.to_css_hex();
    let fg = palette.text_primary.to_css_hex();
    let border = palette.divider.to_css_hex();
    let code_bg = palette.code_bg.to_css_hex();

    let print_css = format!(
        "@page{{margin:16mm;}}\n\
         .print-fallback{{font-family:'Cascadia Mono',Consolas,monospace;white-space:pre-wrap;word-break:break-word;margin:0;}}\n\
         @media print{{\n\
         body{{background:{bg};color:{fg};-webkit-print-color-adjust:exact;print-color-adjust:exact;}}\n\
         main{{max-width:none;padding:0;margin:0;}}\n\
         h1,h2,h3,h4,h5,h6{{break-after:avoid;page-break-after:avoid;}}\n\
         pre,blockquote,table,.alert{{break-inside:avoid;page-break-inside:avoid;}}\n\
         pre{{background:{code_bg};border:1px solid {border};white-space:pre-wrap;word-break:break-word;}}\n\
         a{{color:{fg};text-decoration:underline;}}\n\
         }}\n"
    );

    if let Some(style_end) = html.find("</style>") {
        html.insert_str(style_end, &print_css);
    }

    if doc.blocks.is_empty() {
        let fallback_text = if raw_fallback.trim().is_empty() {
            "(Empty document)"
        } else {
            raw_fallback
        };
        let fallback_block = format!(
            "<pre class=\"print-fallback\">{}</pre>\n",
            escape_html(fallback_text)
        );
        if let Some(main_end) = html.find("</main>") {
            html.insert_str(main_end, &fallback_block);
        }
    }

    let print_script =
        "<script>window.addEventListener('load',function(){window.print();});</script>\n";
    if let Some(body_end) = html.find("</body>") {
        html.insert_str(body_end, print_script);
    }
    html
}

/// Formats a parsed `Document` as a Windows `CF_HTML` (Version:0.9) clipboard payload
/// with exact UTF-8 byte offsets and inline-styled HTML so pasting into Word, Outlook,
/// Teams, or Google Docs preserves Fluent formatting and CVE-2026-20841 link safety.
pub fn format_cf_html(doc: &Document, dark: bool) -> String {
    let palette = if dark {
        SemanticPalette::dark_mica()
    } else {
        SemanticPalette::light_mica()
    };
    format_cf_html_with_palette(doc, &palette)
}

/// Formats a parsed `Document` as a Windows `CF_HTML` (Version:0.9) clipboard payload
/// using an arbitrary `SemanticPalette`.
pub fn format_cf_html_with_palette(doc: &Document, palette: &SemanticPalette) -> String {
    let fg = palette.text_primary.to_css_hex();
    let card = palette.pane_bg.to_css_hex();
    let callout_bg = palette.callout_bg.to_css_hex();
    let border = palette.divider.to_css_hex();
    let code_bg = palette.code_bg.to_css_hex();

    let mut fragment = String::with_capacity(2048);
    let _ = write!(fragment,
        "<div style=\"font-family:'Segoe UI Variable Text','Segoe UI',system-ui,sans-serif;font-size:15px;line-height:1.6;color:{fg};\">"
    );
    render_rich_blocks(
        &doc.blocks,
        &mut fragment,
        palette,
        &card,
        &callout_bg,
        &border,
        &code_bg,
    );
    fragment.push_str("</div>");

    let prefix =
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body><!--StartFragment-->";
    let suffix = "<!--EndFragment--></body></html>";
    let header_template = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
    let header_len = header_template.len();
    let start_html = header_len;
    let start_fragment = start_html + prefix.len();
    let end_fragment = start_fragment + fragment.len();
    let end_html = end_fragment + suffix.len();

    let mut out = String::with_capacity(end_html);
    let _ = write!(out,
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    );
    out.push_str(prefix);
    out.push_str(&fragment);
    out.push_str(suffix);
    out
}

/// Renders a clean, mask-safe plain-text representation directly from the parsed
/// `Document` AST (preserving `.env` `••••••••` secret masking so `Copy Rich Text`
/// never leaks raw secrets into `CF_UNICODETEXT`).
pub fn document_plain_text(doc: &Document) -> String {
    let mut out = String::with_capacity(1024);
    render_plain_blocks(&doc.blocks, &mut out);
    out.trim_end().to_owned()
}

fn render_plain_blocks(blocks: &[DocBlock], out: &mut String) {
    for block in blocks {
        match block {
            DocBlock::Heading { spans, .. } | DocBlock::Paragraph { spans, .. } => {
                out.push_str(&spans_plain_text(spans));
                out.push_str("\n\n");
            }
            DocBlock::CodeBlock { code, .. } => {
                out.push_str(code.trim_end_matches('\n'));
                out.push_str("\n\n");
            }
            DocBlock::BlockQuote { blocks: inner, .. } => {
                let mut nested = String::new();
                render_plain_blocks(inner, &mut nested);
                for line in nested.trim_end().lines() {
                    out.push_str("> ");
                    out.push_str(line);
                    out.push('\n');
                }
                out.push('\n');
            }
            DocBlock::Alert {
                kind,
                blocks: inner,
                ..
            } => {
                let _ = writeln!(out, "[{}]", kind.label());
                let mut nested = String::new();
                render_plain_blocks(inner, &mut nested);
                out.push_str(nested.trim_end());
                out.push_str("\n\n");
            }
            DocBlock::List { items } => {
                for item in items {
                    for _ in 0..item.depth {
                        out.push_str("  ");
                    }
                    if let Some(checked) = item.task {
                        out.push_str(if checked { "[x] " } else { "[ ] " });
                    } else if item.ordered {
                        let _ = write!(out, "{}. ", item.index);
                    } else {
                        out.push_str("- ");
                    }
                    out.push_str(&spans_plain_text(&item.spans));
                    out.push('\n');
                }
                out.push('\n');
            }
            DocBlock::Table { headers, rows, .. } => {
                if !headers.is_empty() {
                    let hdr: Vec<String> = headers.iter().map(|c| spans_plain_text(c)).collect();
                    out.push_str(&hdr.join("\t"));
                    out.push('\n');
                }
                for row in rows {
                    let cols: Vec<String> = row.iter().map(|c| spans_plain_text(c)).collect();
                    out.push_str(&cols.join("\t"));
                    out.push('\n');
                }
                out.push('\n');
            }
            DocBlock::ThematicBreak => {
                out.push_str("---\n\n");
            }
            DocBlock::Frontmatter { entries } => {
                for (k, v) in entries {
                    out.push_str(k);
                    out.push_str(": ");
                    out.push_str(v);
                    out.push('\n');
                }
                out.push('\n');
            }
            DocBlock::Badge { label, detail, .. } => {
                out.push_str(label);
                out.push_str(": ");
                out.push_str(detail);
                out.push_str("\n\n");
            }
            DocBlock::LogLine { text, .. } | DocBlock::DiffLine { text, .. } => {
                out.push_str(text);
                out.push('\n');
            }
        }
    }
}

fn unique_anchor_id(used: &mut Vec<String>, base: &str) -> String {
    if !used.iter().any(|u| u == base) {
        let id = base.to_owned();
        used.push(id.clone());
        return id;
    }
    let mut suffix = 1usize;
    loop {
        let candidate = format!("{base}-{suffix}");
        if !used.iter().any(|u| u == &candidate) {
            used.push(candidate.clone());
            return candidate;
        }
        suffix += 1;
    }
}

fn render_blocks(blocks: &[DocBlock], palette: &SemanticPalette, out: &mut String) {
    let mut used_ids = Vec::new();
    render_blocks_with_ids(blocks, palette, &mut used_ids, out);
}

fn render_blocks_with_ids(
    blocks: &[DocBlock],
    palette: &SemanticPalette,
    used_ids: &mut Vec<String>,
    out: &mut String,
) {
    for block in blocks {
        match block {
            DocBlock::Heading { level, spans, .. } => {
                let lvl = (*level).clamp(1, 6);
                let slug = slugify_heading(&spans_plain_text(spans));
                if slug.is_empty() {
                    let _ = write!(out, "<h{lvl}>");
                } else {
                    let id = unique_anchor_id(used_ids, &slug);
                    let _ = write!(out, "<h{lvl} id=\"{}\">", escape_html_attr(&id));
                }
                render_spans(spans, out);
                let _ = writeln!(out, "</h{lvl}>");
            }
            DocBlock::Paragraph { spans, .. } => {
                out.push_str("<p>");
                render_spans(spans, out);
                out.push_str("</p>\n");
            }
            DocBlock::CodeBlock { lang, code, .. } => {
                if lang.is_empty() {
                    out.push_str("<pre><code>");
                } else {
                    let _ = write!(
                        out,
                        "<pre><code class=\"language-{}\">",
                        escape_html_attr(lang)
                    );
                }
                out.push_str(&escape_html(code));
                out.push_str("</code></pre>\n");
            }
            DocBlock::BlockQuote { blocks: inner, .. } => {
                out.push_str("<blockquote>\n");
                render_blocks_with_ids(inner, palette, used_ids, out);
                out.push_str("</blockquote>\n");
            }
            DocBlock::Alert {
                kind,
                blocks: inner,
                ..
            } => {
                if let Some(scene) = parse_mermaid_alert_scene(inner) {
                    out.push_str("<div class=\"mermaid-diagram\">\n");
                    out.push_str(&render_mermaid_svg(&scene, palette));
                    out.push_str("\n</div>\n");
                    continue;
                }
                let cls = match kind {
                    AlertKind::Note => "alert-note",
                    AlertKind::Tip => "alert-tip",
                    AlertKind::Important => "alert-important",
                    AlertKind::Warning => "alert-warning",
                    AlertKind::Caution => "alert-caution",
                };
                let _ = writeln!(
                    out,
                    "<div class=\"alert {cls}\"><div class=\"alert-title\">{}</div>",
                    kind.label()
                );
                render_blocks_with_ids(inner, palette, used_ids, out);
                out.push_str("</div>\n");
            }
            DocBlock::List { items } => {
                let mut stack: Vec<(bool, u8)> = Vec::new();
                for item in items {
                    while let Some(&(ord, depth)) = stack.last() {
                        if depth > item.depth || (depth == item.depth && ord != item.ordered) {
                            stack.pop();
                            out.push_str(if ord { "</ol>\n" } else { "</ul>\n" });
                        } else {
                            break;
                        }
                    }
                    if stack.last().is_none_or(|&(_, d)| d < item.depth) {
                        if item.ordered {
                            if item.index != 1 {
                                let _ = writeln!(out, "<ol start=\"{}\">", item.index);
                            } else {
                                out.push_str("<ol>\n");
                            }
                        } else {
                            out.push_str("<ul>\n");
                        }
                        stack.push((item.ordered, item.depth));
                    }
                    if let Some(checked) = item.task {
                        let attr = if checked { " checked" } else { "" };
                        let _ = write!(out,
                            "<li style=\"list-style-type:none\"><input type=\"checkbox\" disabled{attr}> "
                        );
                    } else if let Some(fn_id) = footnote_anchor_id(item) {
                        let id = unique_anchor_id(used_ids, &fn_id);
                        let _ = write!(out, "<li id=\"{}\">", escape_html_attr(&id));
                    } else {
                        out.push_str("<li>");
                    }
                    render_spans(&item.spans, out);
                    out.push_str("</li>\n");
                }
                while let Some((ord, _)) = stack.pop() {
                    out.push_str(if ord { "</ol>\n" } else { "</ul>\n" });
                }
            }
            DocBlock::Table {
                headers,
                alignments,
                rows,
                ..
            } => {
                out.push_str("<table>\n<thead><tr>");
                for (i, cell) in headers.iter().enumerate() {
                    let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                    let _ = write!(out, "<th style=\"text-align:{align}\">");
                    render_spans(cell, out);
                    out.push_str("</th>");
                }
                out.push_str("</tr></thead>\n<tbody>\n");
                for row in rows {
                    out.push_str("<tr>");
                    for (i, cell) in row.iter().enumerate() {
                        let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                        let _ = write!(out, "<td style=\"text-align:{align}\">");
                        render_spans(cell, out);
                        out.push_str("</td>");
                    }
                    out.push_str("</tr>\n");
                }
                out.push_str("</tbody>\n</table>\n");
            }
            DocBlock::ThematicBreak => out.push_str("<hr>\n"),
            DocBlock::Frontmatter { entries } => {
                out.push_str(
                    "<table>\n<thead><tr><th>Property</th><th>Value</th></tr></thead>\n<tbody>\n",
                );
                for (k, v) in entries {
                    let _ = writeln!(
                        out,
                        "<tr><td><strong>{}</strong></td><td>{}</td></tr>",
                        escape_html(k),
                        escape_html(v)
                    );
                }
                out.push_str("</tbody>\n</table>\n");
            }
            DocBlock::Badge { label, ok, detail } => {
                let cls = if *ok { "badge-ok" } else { "badge-err" };
                let _ = writeln!(
                    out,
                    "<div class=\"badge {cls}\">{}: {}</div>",
                    escape_html(label),
                    escape_html(detail)
                );
            }
            DocBlock::LogLine { level, text, .. } => {
                let _ = writeln!(
                    out,
                    "<div class=\"log-line log-{}\">{}</div>",
                    escape_html_attr(level),
                    escape_html(text)
                );
            }
            DocBlock::DiffLine { kind, text, .. } => {
                let cls = match kind {
                    DiffLineKind::Added => "diff-add",
                    DiffLineKind::Removed => "diff-del",
                    DiffLineKind::Hunk => "diff-hunk",
                    DiffLineKind::Header | DiffLineKind::Context => "diff-ctx",
                };
                let _ = writeln!(
                    out,
                    "<div class=\"diff-line {cls}\">{}</div>",
                    escape_html(text)
                );
            }
        }
    }
}

pub(crate) fn align_css(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    }
}

fn render_spans(spans: &[DocSpan], out: &mut String) {
    for span in spans {
        let link = span
            .style
            .link
            .as_deref()
            .filter(|h| span.style.link_safe && is_safe_link(h));
        if let Some(href) = link {
            let _ = write!(
                out,
                "<a href=\"{}\" rel=\"noopener noreferrer\">",
                escape_html_attr(href)
            );
        }
        if span.style.bold {
            out.push_str("<strong>");
        }
        if span.style.italic {
            out.push_str("<em>");
        }
        if span.style.strike {
            out.push_str("<del>");
        }
        if span.style.code {
            out.push_str("<code>");
            out.push_str(&escape_html(&span.text));
            out.push_str("</code>");
        } else {
            out.push_str(&escape_html(&span.text).replace('\n', "<br>"));
        }
        if span.style.strike {
            out.push_str("</del>");
        }
        if span.style.italic {
            out.push_str("</em>");
        }
        if span.style.bold {
            out.push_str("</strong>");
        }
        if link.is_some() {
            out.push_str("</a>");
        }
    }
}
