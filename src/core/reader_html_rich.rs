//! Inline-styled rich HTML renderer for Windows `CF_HTML` clipboard payloads.
//! All color values come exclusively from `crate::core::design_tokens::SemanticPalette`.

use crate::core::design_tokens::SemanticPalette;
use crate::core::reader::{AlertKind, Align, DiffLineKind, DocBlock, DocSpan};
use crate::core::reader_html::align_css;
use crate::core::security::{escape_html, escape_html_attr, is_safe_link};
use std::fmt::Write as _;

fn alert_color_hex(palette: &SemanticPalette, kind: AlertKind) -> String {
    match kind {
        AlertKind::Note => palette.alert_note.to_css_hex(),
        AlertKind::Tip => palette.alert_tip.to_css_hex(),
        AlertKind::Important => palette.alert_important.to_css_hex(),
        AlertKind::Warning => palette.alert_warning.to_css_hex(),
        AlertKind::Caution => palette.alert_caution.to_css_hex(),
    }
}

fn log_level_color_hex(palette: &SemanticPalette, level: &str) -> String {
    match level {
        "FATAL" | "ERROR" => palette.alert_caution.to_css_hex(),
        "WARN" => palette.alert_warning.to_css_hex(),
        "INFO" => palette.accent.to_css_hex(),
        "DEBUG" => palette.text_secondary.to_css_hex(),
        _ => palette.text_primary.to_css_hex(),
    }
}

pub(crate) fn render_rich_blocks(
    blocks: &[DocBlock],
    out: &mut String,
    palette: &SemanticPalette,
    card: &str,
    callout_bg: &str,
    border: &str,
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
                let _ = write!(
                    out,
                    "<h{lvl} style=\"margin:16px 0 8px;line-height:1.3;{border_css}\">"
                );
                render_rich_spans(spans, out, code_bg, border);
                let _ = write!(out, "</h{lvl}>");
            }
            DocBlock::Paragraph { spans, .. } => {
                out.push_str("<p style=\"margin:0 0 10px;\">");
                render_rich_spans(spans, out, code_bg, border);
                out.push_str("</p>");
            }
            DocBlock::CodeBlock { code, .. } => {
                let _ = write!(out,
                    "<pre style=\"background:{code_bg};border:1px solid {border};border-radius:6px;padding:12px;font-family:'Cascadia Mono',Consolas,monospace;font-size:13.5px;\"><code>{}</code></pre>",
                    escape_html(code)
                );
            }
            DocBlock::BlockQuote { blocks: inner, .. } => {
                let _ = write!(out,
                    "<blockquote style=\"margin:10px 0;padding:4px 14px;border-left:4px solid {border};\">"
                );
                render_rich_blocks(inner, out, palette, card, callout_bg, border, code_bg);
                out.push_str("</blockquote>");
            }
            DocBlock::Alert {
                kind,
                blocks: inner,
                ..
            } => {
                let alert_hex = alert_color_hex(palette, *kind);
                let _ = write!(out,
                    "<div style=\"margin:12px 0;padding:10px 14px;border-left:4px solid {alert_hex};background:{callout_bg};border-radius:6px;\"><div style=\"font-weight:700;color:{alert_hex};margin-bottom:4px;\">{}</div>",
                    kind.label()
                );
                render_rich_blocks(inner, out, palette, card, callout_bg, border, code_bg);
                out.push_str("</div>");
            }
            DocBlock::List { items } => {
                let mut stack: Vec<(bool, u8)> = Vec::new();
                for item in items {
                    while let Some(&(ord, depth)) = stack.last() {
                        if depth > item.depth || (depth == item.depth && ord != item.ordered) {
                            stack.pop();
                            out.push_str(if ord { "</ol>" } else { "</ul>" });
                        } else {
                            break;
                        }
                    }
                    if stack.last().is_none_or(|&(_, d)| d < item.depth) {
                        if item.ordered {
                            if item.index != 1 {
                                let _ =
                                    write!(out,
                                    "<ol start=\"{}\" style=\"margin:6px 0;padding-left:22px;\">",
                                    item.index
                                );
                            } else {
                                out.push_str("<ol style=\"margin:6px 0;padding-left:22px;\">");
                            }
                        } else {
                            out.push_str("<ul style=\"margin:6px 0;padding-left:22px;\">");
                        }
                        stack.push((item.ordered, item.depth));
                    }
                    if let Some(checked) = item.task {
                        out.push_str("<li style=\"list-style-type:none;\">");
                        out.push_str(if checked { "&#9745; " } else { "&#9744; " });
                    } else {
                        out.push_str("<li>");
                    }
                    render_rich_spans(&item.spans, out, code_bg, border);
                    out.push_str("</li>");
                }
                while let Some((ord, _)) = stack.pop() {
                    out.push_str(if ord { "</ol>" } else { "</ul>" });
                }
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
                    let _ = write!(out,
                        "<th style=\"border:1px solid {border};background:{card};padding:6px 10px;text-align:{align};font-weight:600;\">"
                    );
                    render_rich_spans(cell, out, code_bg, border);
                    out.push_str("</th>");
                }
                out.push_str("</tr></thead><tbody>");
                for row in rows {
                    out.push_str("<tr>");
                    for (i, cell) in row.iter().enumerate() {
                        let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                        let _ = write!(out,
                            "<td style=\"border:1px solid {border};padding:6px 10px;text-align:{align};\">"
                        );
                        render_rich_spans(cell, out, code_bg, border);
                        out.push_str("</td>");
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</tbody></table>");
            }
            DocBlock::ThematicBreak => {
                let _ = write!(
                    out,
                    "<hr style=\"border:none;border-top:1px solid {border};margin:18px 0;\">"
                );
            }
            DocBlock::Frontmatter { entries } => {
                out.push_str(
                    "<table style=\"border-collapse:collapse;width:100%;margin:12px 0;font-size:14px;\"><tbody>",
                );
                for (k, v) in entries {
                    let _ = write!(out,
                        "<tr><td style=\"border:1px solid {border};background:{card};padding:5px 10px;font-weight:600;\">{}</td><td style=\"border:1px solid {border};padding:5px 10px;\">{}</td></tr>",
                        escape_html(k),
                        escape_html(v)
                    );
                }
                out.push_str("</tbody></table>");
            }
            DocBlock::Badge { label, ok, detail } => {
                let (pill_bg, pill_fg) = if *ok {
                    (
                        palette.pill_ok_bg.to_css_hex(),
                        palette.pill_ok_fg.to_css_hex(),
                    )
                } else {
                    (
                        palette.pill_err_bg.to_css_hex(),
                        palette.pill_err_fg.to_css_hex(),
                    )
                };
                let _ = write!(out,
                    "<div style=\"display:inline-block;margin:6px 0 12px;padding:3px 10px;border-radius:999px;font-size:13px;font-weight:600;background:{pill_bg};color:{pill_fg};border:1px solid {border};\">{}: {}</div>",
                    escape_html(label),
                    escape_html(detail)
                );
            }
            DocBlock::LogLine { level, text, .. } => {
                let color = log_level_color_hex(palette, level);
                let _ = write!(out,
                    "<div style=\"font-family:'Cascadia Mono',Consolas,monospace;font-size:13.5px;white-space:pre-wrap;padding:1px 8px;color:{color};\">{}</div>",
                    escape_html(text)
                );
            }
            DocBlock::DiffLine { kind, text, .. } => {
                let extra = match kind {
                    DiffLineKind::Added => format!(
                        "background:{};color:{};",
                        palette.diff_add_bg.to_css_hex(),
                        palette.pill_ok_fg.to_css_hex()
                    ),
                    DiffLineKind::Removed => format!(
                        "background:{};color:{};",
                        palette.diff_del_bg.to_css_hex(),
                        palette.pill_err_fg.to_css_hex()
                    ),
                    DiffLineKind::Hunk => {
                        format!("color:{};font-weight:600;", palette.accent.to_css_hex())
                    }
                    DiffLineKind::Header => format!(
                        "color:{};font-weight:600;",
                        palette.text_secondary.to_css_hex()
                    ),
                    DiffLineKind::Context => {
                        format!("color:{};", palette.text_primary.to_css_hex())
                    }
                };
                let _ = write!(out,
                    "<div style=\"font-family:'Cascadia Mono',Consolas,monospace;font-size:13.5px;white-space:pre-wrap;padding:1px 8px;{extra}\">{}</div>",
                    escape_html(text)
                );
            }
        }
    }
}

fn render_rich_spans(spans: &[DocSpan], out: &mut String, code_bg: &str, border: &str) {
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
            let _ = write!(
                out,
                "<code style=\"font-family:'Cascadia Mono',Consolas,monospace;font-size:0.9em;background:{code_bg};border:1px solid {border};border-radius:4px;padding:1px 5px;\">{}</code>",
                escape_html(&span.text)
            );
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
