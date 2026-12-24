//! Inline-styled rich HTML renderer for Windows `CF_HTML` clipboard payloads.
//! All color values come exclusively from `crate::core::design_tokens::SemanticPalette`.

use crate::core::design_tokens::{Rgb, SemanticPalette};
use crate::core::reader::{
    footnote_anchor_id, AlertKind, Align, DiffLineKind, DocBlock, DocSpan, ListItem,
};
use crate::core::reader_html::{align_css, push_hex, push_u64, unique_anchor_id};
use crate::core::security::{escape_html, escape_html_attr, is_safe_link};

const MONO_CSS: &str = "font-family:'Cascadia Mono',Consolas,monospace;font-size:13.5px;";
const TBL_OPEN: &str =
    "<table style=\"border-collapse:collapse;width:100%;margin:12px 0;font-size:14px;\">";

#[inline(never)]
fn push_cell_open(
    out: &mut String,
    tag: &str,
    border: Rgb,
    bg: Option<Rgb>,
    pad: &str,
    align: Option<&str>,
    bold: bool,
) {
    out.push('<');
    out.push_str(tag);
    out.push_str(" style=\"border:1px solid ");
    push_hex(out, border);
    if let Some(bg) = bg {
        out.push_str(";background:");
        push_hex(out, bg);
    }
    out.push_str(";padding:");
    out.push_str(pad);
    if let Some(a) = align {
        out.push_str(";text-align:");
        out.push_str(a);
    }
    if bold {
        out.push_str(";font-weight:600");
    }
    out.push_str(";\">");
}

#[inline(never)]
pub(crate) fn render_list_items(
    items: &[ListItem],
    out: &mut String,
    code_style: Option<(Rgb, Rgb)>,
    mut used_ids: Option<&mut Vec<String>>,
) {
    let mut stack: Vec<(bool, u8)> = Vec::new();
    let rich = used_ids.is_none();
    let nl = if rich { "" } else { "\n" };
    let list_style = if rich {
        " style=\"margin:6px 0;padding-left:22px;\""
    } else {
        ""
    };
    for item in items {
        while let Some(&(ord, depth)) = stack.last() {
            if depth > item.depth || (depth == item.depth && ord != item.ordered) {
                stack.pop();
                out.push_str(if ord { "</ol>" } else { "</ul>" });
                out.push_str(nl);
            } else {
                break;
            }
        }
        if stack.last().is_none_or(|&(_, d)| d < item.depth) {
            out.push_str(if item.ordered { "<ol" } else { "<ul" });
            if item.ordered && item.index != 1 {
                out.push_str(" start=\"");
                push_u64(out, item.index);
                out.push('"');
            }
            out.push_str(list_style);
            out.push('>');
            out.push_str(nl);
            stack.push((item.ordered, item.depth));
        }
        if let Some(checked) = item.task {
            if rich {
                out.push_str("<li style=\"list-style-type:none;\">");
                out.push_str(if checked { "&#9745; " } else { "&#9744; " });
            } else {
                out.push_str(
                    "<li style=\"list-style-type:none\"><input type=\"checkbox\" disabled",
                );
                if checked {
                    out.push_str(" checked");
                }
                out.push_str("> ");
            }
        } else if let Some(ref mut ids) = used_ids {
            if let Some(fn_id) = footnote_anchor_id(item) {
                let id = unique_anchor_id(ids, &fn_id);
                out.push_str("<li id=\"");
                out.push_str(&escape_html_attr(&id));
                out.push_str("\">");
            } else {
                out.push_str("<li>");
            }
        } else {
            out.push_str("<li>");
        }
        render_spans_with_code(&item.spans, out, code_style);
        out.push_str("</li>");
        out.push_str(nl);
    }
    while let Some((ord, _)) = stack.pop() {
        out.push_str(if ord { "</ol>" } else { "</ul>" });
        out.push_str(nl);
    }
}

#[inline(never)]
pub(crate) fn render_spans_with_code(
    spans: &[DocSpan],
    out: &mut String,
    code_style: Option<(Rgb, Rgb)>,
) {
    for span in spans {
        let link = span
            .style
            .link
            .as_deref()
            .filter(|h| span.style.link_safe && is_safe_link(h));
        if let Some(href) = link {
            out.push_str("<a href=\"");
            out.push_str(&escape_html_attr(href));
            out.push_str("\" rel=\"noopener noreferrer\">");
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
            if let Some((code_bg, border)) = code_style {
                out.push_str("<code style=\"font-family:'Cascadia Mono',Consolas,monospace;font-size:0.9em;background:");
                push_hex(out, code_bg);
                out.push_str(";border:1px solid ");
                push_hex(out, border);
                out.push_str(";border-radius:4px;padding:1px 5px;\">");
            } else {
                out.push_str("<code>");
            }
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

fn alert_color(palette: &SemanticPalette, kind: AlertKind) -> Rgb {
    match kind {
        AlertKind::Note => palette.alert_note,
        AlertKind::Tip => palette.alert_tip,
        AlertKind::Important => palette.alert_important,
        AlertKind::Warning => palette.alert_warning,
        AlertKind::Caution => palette.alert_caution,
    }
}

fn log_level_color(palette: &SemanticPalette, level: &str) -> Rgb {
    match level {
        "FATAL" | "ERROR" => palette.alert_caution,
        "WARN" => palette.alert_warning,
        "INFO" => palette.accent,
        "DEBUG" => palette.text_secondary,
        _ => palette.text_primary,
    }
}

pub(crate) fn render_rich_blocks(blocks: &[DocBlock], out: &mut String, palette: &SemanticPalette) {
    let (card, callout_bg, border, code_bg) = (
        palette.pane_bg,
        palette.callout_bg,
        palette.divider,
        palette.code_bg,
    );
    let cs = Some((code_bg, border));
    for block in blocks {
        match block {
            DocBlock::Heading { level, spans, .. } => {
                let lvl = (*level).clamp(1, 6);
                let lv = (b'0' + lvl) as char;
                out.push_str("<h");
                out.push(lv);
                out.push_str(" style=\"margin:16px 0 8px;line-height:1.3;");
                if lvl <= 2 {
                    out.push_str("border-bottom:1px solid ");
                    push_hex(out, border);
                    out.push_str(";padding-bottom:4px;");
                }
                out.push_str("\">");
                render_spans_with_code(spans, out, cs);
                out.push_str("</h");
                out.push(lv);
                out.push('>');
            }
            DocBlock::Paragraph { spans, .. } => {
                out.push_str("<p style=\"margin:0 0 10px;\">");
                render_spans_with_code(spans, out, cs);
                out.push_str("</p>");
            }
            DocBlock::CodeBlock { code, .. } => {
                out.push_str("<pre style=\"background:");
                push_hex(out, code_bg);
                out.push_str(";border:1px solid ");
                push_hex(out, border);
                out.push_str(";border-radius:6px;padding:12px;");
                out.push_str(MONO_CSS);
                out.push_str("\"><code>");
                out.push_str(&escape_html(code));
                out.push_str("</code></pre>");
            }
            DocBlock::BlockQuote { blocks: inner, .. } => {
                out.push_str(
                    "<blockquote style=\"margin:10px 0;padding:4px 14px;border-left:4px solid ",
                );
                push_hex(out, border);
                out.push_str(";\">");
                render_rich_blocks(inner, out, palette);
                out.push_str("</blockquote>");
            }
            DocBlock::Alert {
                kind,
                blocks: inner,
                ..
            } => {
                let alert_hex = alert_color(palette, *kind);
                out.push_str("<div style=\"margin:12px 0;padding:10px 14px;border-left:4px solid ");
                push_hex(out, alert_hex);
                out.push_str(";background:");
                push_hex(out, callout_bg);
                out.push_str(";border-radius:6px;\"><div style=\"font-weight:700;color:");
                push_hex(out, alert_hex);
                out.push_str(";margin-bottom:4px;\">");
                out.push_str(kind.label());
                out.push_str("</div>");
                render_rich_blocks(inner, out, palette);
                out.push_str("</div>");
            }
            DocBlock::List { items } => {
                render_list_items(items, out, cs, None);
            }
            DocBlock::Table {
                headers,
                alignments,
                rows,
                ..
            } => {
                out.push_str(TBL_OPEN);
                out.push_str("<thead><tr>");
                for (i, cell) in headers.iter().enumerate() {
                    let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                    push_cell_open(out, "th", border, Some(card), "6px 10px", Some(align), true);
                    render_spans_with_code(cell, out, cs);
                    out.push_str("</th>");
                }
                out.push_str("</tr></thead><tbody>");
                for row in rows {
                    out.push_str("<tr>");
                    for (i, cell) in row.iter().enumerate() {
                        let align = align_css(alignments.get(i).copied().unwrap_or(Align::Left));
                        push_cell_open(out, "td", border, None, "6px 10px", Some(align), false);
                        render_spans_with_code(cell, out, cs);
                        out.push_str("</td>");
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</tbody></table>");
            }
            DocBlock::ThematicBreak => {
                out.push_str("<hr style=\"border:none;border-top:1px solid ");
                push_hex(out, border);
                out.push_str(";margin:18px 0;\">");
            }
            DocBlock::MathBlock { latex, .. } => {
                out.push_str(
                    "<div style=\"text-align:center;margin:14px 0;padding:10px;background:",
                );
                push_hex(out, code_bg);
                out.push_str(";border:1px solid ");
                push_hex(out, border);
                out.push_str(";border-radius:6px;\">");
                out.push_str(&crate::core::reader_math_visual::render_mathml(latex));
                out.push_str("</div>");
            }
            DocBlock::Frontmatter { entries } => {
                out.push_str(TBL_OPEN);
                out.push_str("<tbody>");
                for (k, v) in entries {
                    out.push_str("<tr>");
                    push_cell_open(out, "td", border, Some(card), "5px 10px", None, true);
                    out.push_str(&escape_html(k));
                    out.push_str("</td>");
                    push_cell_open(out, "td", border, None, "5px 10px", None, false);
                    out.push_str(&escape_html(v));
                    out.push_str("</td></tr>");
                }
                out.push_str("</tbody></table>");
            }
            DocBlock::Badge { label, ok, detail } => {
                let (pill_bg, pill_fg) = if *ok {
                    (palette.pill_ok_bg, palette.pill_ok_fg)
                } else {
                    (palette.pill_err_bg, palette.pill_err_fg)
                };
                out.push_str("<div style=\"display:inline-block;margin:6px 0 12px;padding:3px 10px;border-radius:999px;font-size:13px;font-weight:600;background:");
                push_hex(out, pill_bg);
                out.push_str(";color:");
                push_hex(out, pill_fg);
                out.push_str(";border:1px solid ");
                push_hex(out, border);
                out.push_str(";\">");
                out.push_str(&escape_html(label));
                out.push_str(": ");
                out.push_str(&escape_html(detail));
                out.push_str("</div>");
            }
            DocBlock::LogLine { level, text, .. } => {
                out.push_str("<div style=\"");
                out.push_str(MONO_CSS);
                out.push_str("white-space:pre-wrap;padding:1px 8px;color:");
                push_hex(out, log_level_color(palette, level));
                out.push_str(";\">");
                out.push_str(&escape_html(text));
                out.push_str("</div>");
            }
            DocBlock::DiffLine { kind, text, .. } => {
                out.push_str("<div style=\"");
                out.push_str(MONO_CSS);
                out.push_str("white-space:pre-wrap;padding:1px 8px;");
                let (bg, fg, bold) = match kind {
                    DiffLineKind::Added => (Some(palette.diff_add_bg), palette.pill_ok_fg, false),
                    DiffLineKind::Removed => {
                        (Some(palette.diff_del_bg), palette.pill_err_fg, false)
                    }
                    DiffLineKind::Hunk => (None, palette.accent, true),
                    DiffLineKind::Header => (None, palette.text_secondary, true),
                    DiffLineKind::Context => (None, palette.text_primary, false),
                };
                if let Some(bg) = bg {
                    out.push_str("background:");
                    push_hex(out, bg);
                    out.push(';');
                }
                out.push_str("color:");
                push_hex(out, fg);
                out.push(';');
                if bold {
                    out.push_str("font-weight:600;");
                }
                out.push_str("\">");
                out.push_str(&escape_html(text));
                out.push_str("</div>");
            }
        }
    }
}
