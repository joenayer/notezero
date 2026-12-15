//! XSS-safe standalone HTML5 exporter for NoteZero `Document` AST.

use crate::core::reader::{AlertKind, Align, DiffLineKind, DocBlock, DocSpan, Document};
use crate::core::security::{escape_html, escape_html_attr, is_safe_link};

/// Exports a parsed `Document` to a self-contained, XSS-safe HTML5 page.
/// All text is HTML-escaped and all links are validated through `is_safe_link`.
pub fn export_html(doc: &Document, title: &str, dark: bool) -> String {
    let (bg, fg, muted, card, callout_bg, border, accent, code_bg) = if dark {
        (
            "#1e1e1e", "#e8e8e8", "#a0a0a0", "#25282e", "#1c2836", "#3a3d44", "#60cdff", "#2a2d33",
        )
    } else {
        (
            "#ffffff", "#1b1f24", "#5b6572", "#f7f9fc", "#f0f6fc", "#e0e5ec", "#0067c0", "#f3f5f9",
        )
    };

    let mut out = String::with_capacity(4096);
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n");
    out.push_str("<title>");
    out.push_str(&escape_html(title));
    out.push_str("</title>\n<style>\n");
    out.push_str(&format!(
        "body{{margin:0;background:{bg};color:{fg};font:15px/1.65 'Segoe UI',system-ui,sans-serif;}}\n\
         main{{max-width:780px;margin:0 auto;padding:32px 24px 64px;}}\n\
         h1,h2,h3,h4,h5,h6{{line-height:1.3;margin:1.4em 0 0.5em;}}\n\
         h1,h2{{border-bottom:1px solid {border};padding-bottom:6px;}}\n\
         a{{color:{accent};text-decoration:none;}}a:hover{{text-decoration:underline;}}\n\
         code{{background:{code_bg};padding:2px 5px;border-radius:4px;font-family:Consolas,monospace;font-size:0.9em;}}\n\
         pre{{background:{code_bg};border:1px solid {border};border-radius:8px;padding:14px 16px;overflow-x:auto;}}\n\
         pre code{{background:none;padding:0;}}\n\
         blockquote{{margin:1em 0;padding:4px 16px;border-left:4px solid {border};color:{muted};}}\n\
         .alert{{margin:1em 0;padding:12px 16px;border-left:4px solid {accent};background:{callout_bg};border-radius:6px;}}\n\
         .alert-title{{font-weight:700;margin-bottom:4px;}}\n\
         .alert-warning{{border-left-color:#c97a00;}}.alert-caution{{border-left-color:#c42b1c;}}\n\
         .alert-tip{{border-left-color:#0f7b0f;}}.alert-important{{border-left-color:#8250df;}}\n\
         table{{border-collapse:collapse;width:100%;margin:1em 0;font-size:0.95em;}}\n\
         th,td{{border:1px solid {border};padding:6px 10px;}}\n\
         th{{background:{card};font-weight:600;}}\n\
         tr:nth-child(even) td{{background:{card};}}\n\
         .badge{{display:inline-block;padding:3px 10px;border-radius:999px;font-size:0.85em;font-weight:600;margin-bottom:12px;border:1px solid {border};}}\n\
         .badge-ok{{color:#0f7b0f;}}.badge-err{{color:#c42b1c;}}\n\
         .log-line,.diff-line{{font-family:Consolas,monospace;font-size:13px;white-space:pre-wrap;padding:1px 8px;}}\n\
         .diff-add{{background:rgba(46,160,67,0.18);}}.diff-del{{background:rgba(248,81,73,0.18);}}.diff-hunk{{color:{accent};font-weight:600;}}\n\
         .log-ERROR,.log-FATAL{{color:#c42b1c;}}.log-WARN{{color:#c97a00;}}.log-INFO{{color:{accent};}}.log-DEBUG{{color:{muted};}}\n\
         hr{{border:none;border-top:1px solid {border};margin:24px 0;}}\n"
    ));
    out.push_str("</style>\n</head>\n<body>\n<main>\n");
    render_blocks(&doc.blocks, &mut out);
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

/// Formats a parsed `Document` as a Windows `CF_HTML` (Version:0.9) clipboard payload
/// with exact UTF-8 byte offsets and inline-styled HTML so pasting into Word, Outlook,
/// Teams, or Google Docs preserves Fluent formatting and CVE-2026-20841 link safety.
pub fn format_cf_html(doc: &Document, dark: bool) -> String {
    let (fg, card, callout_bg, border, accent, code_bg) = if dark {
        (
            "#e8e8e8", "#25282e", "#1c2836", "#3a3d44", "#60cdff", "#2a2d33",
        )
    } else {
        (
            "#1b1f24", "#f7f9fc", "#f0f6fc", "#e0e5ec", "#0067c0", "#f3f5f9",
        )
    };

    let mut fragment = String::with_capacity(2048);
    fragment.push_str(&format!(
        "<div style=\"font-family:'Segoe UI',system-ui,sans-serif;font-size:15px;line-height:1.6;color:{fg};\">"
    ));
    render_rich_blocks(
        &doc.blocks,
        &mut fragment,
        card,
        callout_bg,
        border,
        accent,
        code_bg,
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
    out.push_str(&format!(
        "Version:0.9\r\nStartHTML:{start_html:010}\r\nEndHTML:{end_html:010}\r\nStartFragment:{start_fragment:010}\r\nEndFragment:{end_fragment:010}\r\n"
    ));
    out.push_str(prefix);
    out.push_str(&fragment);
    out.push_str(suffix);
    out
}

fn render_rich_blocks(
    blocks: &[DocBlock],
    out: &mut String,
    card: &str,
    callout_bg: &str,
    border: &str,
    accent: &str,
    code_bg: &str,
) {
    for block in blocks {
        match block {
            DocBlock::Heading { level, spans, .. } => {
                let lvl = (*level).clamp(1, 6);
                let border_css = if lvl <= 2 {
                    format!("border-bottom:1px solid {border};padding-bottom:4px;")
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "<h{lvl} style=\"margin:16px 0 8px;line-height:1.3;{border_css}\">"
                ));
                render_spans(spans, out);
                out.push_str(&format!("</h{lvl}>"));
            }
            DocBlock::Paragraph { spans, .. } => {
                out.push_str("<p style=\"margin:0 0 10px;\">");
                render_spans(spans, out);
                out.push_str("</p>");
            }
            DocBlock::CodeBlock { code, .. } => {
                out.push_str(&format!(
                    "<pre style=\"background:{code_bg};border:1px solid {border};border-radius:6px;padding:12px;font-family:Consolas,monospace;font-size:13px;\"><code>{}</code></pre>",
                    escape_html(code)
                ));
            }
            DocBlock::BlockQuote { blocks: inner, .. } => {
                out.push_str(&format!(
                    "<blockquote style=\"margin:10px 0;padding:4px 14px;border-left:4px solid {border};\">"
                ));
                render_rich_blocks(inner, out, card, callout_bg, border, accent, code_bg);
                out.push_str("</blockquote>");
            }
            DocBlock::Alert {
                kind,
                blocks: inner,
                ..
            } => {
                out.push_str(&format!(
                    "<div style=\"margin:12px 0;padding:10px 14px;border-left:4px solid {accent};background:{callout_bg};border-radius:6px;\"><div style=\"font-weight:700;color:{accent};margin-bottom:4px;\">{}</div>",
                    kind.label()
                ));
                render_rich_blocks(inner, out, card, callout_bg, border, accent, code_bg);
                out.push_str("</div>");
            }
            DocBlock::List { items } => {
                out.push_str("<ul style=\"margin:8px 0;padding-left:22px;\">");
                for item in items {
                    out.push_str("<li>");
                    if let Some(checked) = item.task {
                        out.push_str(if checked { "&#9745; " } else { "&#9744; " });
                    }
                    render_spans(&item.spans, out);
                    out.push_str("</li>");
                }
                out.push_str("</ul>");
            }
            DocBlock::Table {
                headers,
                alignments,
                rows,
                ..
            } => {
                out.push_str(
                    "<table style=\"border-collapse:collapse;width:100%;margin:12px 0;font-size:14px;\"><thead><tr>",
                );
                for (i, cell) in headers.iter().enumerate() {
                    let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                    out.push_str(&format!(
                        "<th style=\"border:1px solid {border};background:{card};padding:6px 10px;text-align:{align};font-weight:600;\">"
                    ));
                    render_spans(cell, out);
                    out.push_str("</th>");
                }
                out.push_str("</tr></thead><tbody>");
                for row in rows {
                    out.push_str("<tr>");
                    for (i, cell) in row.iter().enumerate() {
                        let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                        out.push_str(&format!(
                            "<td style=\"border:1px solid {border};padding:6px 10px;text-align:{align};\">"
                        ));
                        render_spans(cell, out);
                        out.push_str("</td>");
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</tbody></table>");
            }
            DocBlock::ThematicBreak => {
                out.push_str(&format!(
                    "<hr style=\"border:none;border-top:1px solid {border};margin:18px 0;\">"
                ));
            }
            DocBlock::Frontmatter { entries } => {
                out.push_str(
                    "<table style=\"border-collapse:collapse;width:100%;margin:12px 0;font-size:14px;\"><tbody>",
                );
                for (k, v) in entries {
                    out.push_str(&format!(
                        "<tr><td style=\"border:1px solid {border};background:{card};padding:5px 10px;font-weight:600;\">{}</td><td style=\"border:1px solid {border};padding:5px 10px;\">{}</td></tr>",
                        escape_html(k),
                        escape_html(v)
                    ));
                }
                out.push_str("</tbody></table>");
            }
            DocBlock::Badge { label, detail, .. } => {
                out.push_str(&format!(
                    "<p style=\"margin:6px 0;font-weight:600;\">{}: {}</p>",
                    escape_html(label),
                    escape_html(detail)
                ));
            }
            DocBlock::LogLine { text, .. } | DocBlock::DiffLine { text, .. } => {
                out.push_str(&format!(
                    "<div style=\"font-family:Consolas,monospace;font-size:13px;white-space:pre-wrap;\">{}</div>",
                    escape_html(text)
                ));
            }
        }
    }
}

fn render_blocks(blocks: &[DocBlock], out: &mut String) {
    for block in blocks {
        match block {
            DocBlock::Heading { level, spans, .. } => {
                let lvl = (*level).clamp(1, 6);
                out.push_str(&format!("<h{lvl}>"));
                render_spans(spans, out);
                out.push_str(&format!("</h{lvl}>\n"));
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
                    out.push_str(&format!(
                        "<pre><code class=\"language-{}\">",
                        escape_html_attr(lang)
                    ));
                }
                out.push_str(&escape_html(code));
                out.push_str("</code></pre>\n");
            }
            DocBlock::BlockQuote { blocks: inner, .. } => {
                out.push_str("<blockquote>\n");
                render_blocks(inner, out);
                out.push_str("</blockquote>\n");
            }
            DocBlock::Alert {
                kind,
                blocks: inner,
                ..
            } => {
                let cls = match kind {
                    AlertKind::Note => "alert-note",
                    AlertKind::Tip => "alert-tip",
                    AlertKind::Important => "alert-important",
                    AlertKind::Warning => "alert-warning",
                    AlertKind::Caution => "alert-caution",
                };
                out.push_str(&format!(
                    "<div class=\"alert {cls}\"><div class=\"alert-title\">{}</div>\n",
                    kind.label()
                ));
                render_blocks(inner, out);
                out.push_str("</div>\n");
            }
            DocBlock::List { items } => {
                out.push_str("<ul>\n");
                for item in items {
                    let indent = usize::from(item.depth) * 20;
                    out.push_str(&format!("<li style=\"margin-left:{indent}px\">"));
                    if let Some(checked) = item.task {
                        let attr = if checked { " checked" } else { "" };
                        out.push_str(&format!("<input type=\"checkbox\" disabled{attr}> "));
                    } else if item.ordered {
                        out.push_str(&format!("{}. ", item.index));
                    }
                    render_spans(&item.spans, out);
                    out.push_str("</li>\n");
                }
                out.push_str("</ul>\n");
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
                    out.push_str(&format!("<th style=\"text-align:{align}\">"));
                    render_spans(cell, out);
                    out.push_str("</th>");
                }
                out.push_str("</tr></thead>\n<tbody>\n");
                for row in rows {
                    out.push_str("<tr>");
                    for (i, cell) in row.iter().enumerate() {
                        let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                        out.push_str(&format!("<td style=\"text-align:{align}\">"));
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
                    out.push_str(&format!(
                        "<tr><td><strong>{}</strong></td><td>{}</td></tr>\n",
                        escape_html(k),
                        escape_html(v)
                    ));
                }
                out.push_str("</tbody>\n</table>\n");
            }
            DocBlock::Badge { label, ok, detail } => {
                let cls = if *ok { "badge-ok" } else { "badge-err" };
                out.push_str(&format!(
                    "<div class=\"badge {cls}\">{}: {}</div>\n",
                    escape_html(label),
                    escape_html(detail)
                ));
            }
            DocBlock::LogLine { level, text, .. } => {
                out.push_str(&format!(
                    "<div class=\"log-line log-{}\">{}</div>\n",
                    escape_html_attr(level),
                    escape_html(text)
                ));
            }
            DocBlock::DiffLine { kind, text, .. } => {
                let cls = match kind {
                    DiffLineKind::Added => "diff-add",
                    DiffLineKind::Removed => "diff-del",
                    DiffLineKind::Hunk => "diff-hunk",
                    DiffLineKind::Header | DiffLineKind::Context => "diff-ctx",
                };
                out.push_str(&format!(
                    "<div class=\"diff-line {cls}\">{}</div>\n",
                    escape_html(text)
                ));
            }
        }
    }
}

fn align_css(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    }
}

fn render_spans(spans: &[DocSpan], out: &mut String) {
    for span in spans {
        let mut content = if span.style.code {
            format!("<code>{}</code>", escape_html(&span.text))
        } else {
            escape_html(&span.text).replace('\n', "<br>")
        };
        if span.style.strike {
            content = format!("<del>{content}</del>");
        }
        if span.style.italic {
            content = format!("<em>{content}</em>");
        }
        if span.style.bold {
            content = format!("<strong>{content}</strong>");
        }
        if let Some(ref href) = span.style.link {
            if span.style.link_safe && is_safe_link(href) {
                content = format!(
                    "<a href=\"{}\" rel=\"noopener noreferrer\">{}</a>",
                    escape_html_attr(href),
                    content
                );
            }
        }
        out.push_str(&content);
    }
}
