//! XSS-safe standalone HTML5 exporter for RustyPad `Document` AST,
//! styled with the RustyPad Oxidized Copper + Obsidian/Alabaster design language.

use crate::core::reader::{AlertKind, Align, DiffLineKind, DocBlock, DocSpan, Document};
use crate::core::security::{escape_html, escape_html_attr, is_safe_link};

/// Exports a parsed `Document` to a self-contained, XSS-safe HTML5 page.
/// All text is HTML-escaped and all links are validated through `is_safe_link`.
pub fn export_html(doc: &Document, title: &str, dark: bool) -> String {
    let (
        bg,
        elevated,
        card,
        border,
        fg,
        muted,
        accent,
        accent_hover,
        accent_tint,
        warn,
        warn_tint,
        success,
        success_tint,
        danger,
        danger_tint,
    ) = if dark {
        (
            "#1E1F22", "#272A30", "#23262C", "#343840", "#F2F4F8", "#A6AEBC", "#D96B27",
            "#E57A35", "#33241C", "#E5A93C", "#332B1D", "#4D8B68", "#1D2D24", "#D94B4B",
            "#331E1E",
        )
    } else {
        (
            "#FAF8F5", "#F0ECE6", "#F5F2EC", "#DDD6CC", "#1E1F22", "#5C626E", "#C45A1B",
            "#D96B27", "#FDF1E8", "#B87D14", "#FBF3E0", "#357350", "#E9F4EE", "#C03535",
            "#FBECEC",
        )
    };

    let mut out = String::with_capacity(4096);
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n");
    out.push_str("<title>");
    out.push_str(&escape_html(title));
    out.push_str("</title>\n<style>\n");
    out.push_str(&format!(
        "body{{margin:0;background:{bg};color:{fg};font:15px/1.65 'Segoe UI Variable Text','Segoe UI',system-ui,sans-serif;}}\n\
         main{{max-width:780px;margin:0 auto;padding:32px 24px 64px;}}\n\
         h1,h2{{font-family:'Segoe UI Variable Display','Segoe UI',system-ui,sans-serif;line-height:1.3;margin:1.4em 0 0.5em;border-bottom:1px solid {border};padding-bottom:6px;}}\n\
         h3,h4,h5,h6{{line-height:1.35;margin:1.3em 0 0.45em;}}\n\
         a{{color:{accent};text-decoration:none;}}a:hover{{color:{accent_hover};text-decoration:underline;}}\n\
         code{{background:{card};border:1px solid {border};padding:1px 5px;border-radius:4px;font-family:'Cascadia Code',Consolas,monospace;font-size:0.9em;}}\n\
         pre{{background:{card};border:1px solid {border};border-radius:8px;padding:14px 16px;overflow-x:auto;}}\n\
         pre code{{background:none;border:none;padding:0;}}\n\
         blockquote{{margin:1em 0;padding:4px 16px;border-left:4px solid {border};color:{muted};}}\n\
         .alert{{margin:1em 0;padding:12px 16px;border-left:4px solid {accent};background:{accent_tint};border-radius:6px;}}\n\
         .alert-title{{font-weight:700;margin-bottom:4px;color:{accent};}}\n\
         .alert-tip{{border-left-color:{success};background:{success_tint};}}.alert-tip .alert-title{{color:{success};}}\n\
         .alert-important{{border-left-color:{accent_hover};background:{accent_tint};}}.alert-important .alert-title{{color:{accent_hover};}}\n\
         .alert-warning{{border-left-color:{warn};background:{warn_tint};}}.alert-warning .alert-title{{color:{warn};}}\n\
         .alert-caution{{border-left-color:{danger};background:{danger_tint};}}.alert-caution .alert-title{{color:{danger};}}\n\
         table{{border-collapse:collapse;width:100%;margin:1em 0;font-size:0.95em;}}\n\
         th,td{{border:1px solid {border};padding:7px 10px;}}\n\
         th{{background:{elevated};font-weight:600;}}\n\
         tr:nth-child(even) td{{background:{card};}}\n\
         .badge{{display:inline-block;padding:3px 10px;border-radius:999px;font-size:0.85em;font-weight:600;margin-bottom:12px;background:{elevated};border:1px solid {border};}}\n\
         .badge-ok{{color:{success};}}.badge-err{{color:{danger};}}\n\
         .log-line,.diff-line{{font-family:'Cascadia Code',Consolas,monospace;font-size:13px;white-space:pre-wrap;padding:1px 8px;}}\n\
         .diff-add{{background:{success_tint};}}.diff-del{{background:{danger_tint};}}.diff-hunk{{background:{elevated};color:{accent};font-weight:600;}}\n\
         .log-ERROR,.log-FATAL{{color:{danger};}}.log-WARN{{color:{warn};}}.log-INFO{{color:{accent};}}.log-DEBUG{{color:{muted};}}\n\
         hr{{border:none;border-top:1px solid {border};margin:24px 0;}}\n"
    ));
    out.push_str("</style>\n</head>\n<body>\n<main>\n");
    render_blocks(&doc.blocks, &mut out);
    out.push_str("</main>\n</body>\n</html>\n");
    out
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
                out.push_str("<table>\n<thead><tr><th>Property</th><th>Value</th></tr></thead>\n<tbody>\n");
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
