//! Pure-Rust, zero-crate semantic HTML Reader (`DocFormat::Html`).
//! Skips `<head>`, `<style>`, `<script>`, `<noscript>`, `<template>`, and comments,
//! extracts `<title>` into a summary `Badge`, and renders headings (`<h1>`–`<h6>`),
//! paragraphs, links (guarded by `is_safe_link`), lists, tables, code blocks, and quotes.

use crate::core::reader::{Align, DocBlock, DocFormat, DocSpan, Document, ListItem, SpanStyle};
use crate::core::reader_md_tables::try_html_entity;
use crate::core::reader_xml::{tokenize_xml_markup, XmlToken};
use crate::core::security::is_safe_link;

/// Decodes common HTML entities (`&amp;`, `&lt;`, `&mdash;`, `&#...;`) in text.
pub(crate) fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some((decoded, next_i)) = try_html_entity(input, i) {
                out.push_str(&decoded);
                i = next_i;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn collapse_ws(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = false;
    for ch in input.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

fn is_skipped_container(tag: &str) -> bool {
    matches!(
        tag,
        "head" | "style" | "script" | "noscript" | "template" | "svg"
    )
}

fn heading_level(tag: &str) -> Option<u8> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

fn find_attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

struct HtmlBuilder {
    blocks: Vec<DocBlock>,
    title: Option<String>,
    inline_buf: Vec<DocSpan>,
    inline_line: usize,
    heading_lvl: Option<u8>,
    in_pre: bool,
    pre_buf: String,
    pre_line: usize,
    in_quote: bool,
    quote_blocks: Vec<DocBlock>,
    quote_line: usize,
    list_stack: Vec<(bool, u64)>,
    list_items: Vec<ListItem>,
    in_li: bool,
    li_line: usize,
    in_table: bool,
    table_line: usize,
    table_headers: Vec<Vec<DocSpan>>,
    table_rows: Vec<Vec<Vec<DocSpan>>>,
    cur_row: Vec<Vec<DocSpan>>,
    cur_row_is_header: bool,
    in_cell: bool,
    style_stack: Vec<SpanStyle>,
}

impl HtmlBuilder {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            title: None,
            inline_buf: Vec::new(),
            inline_line: 1,
            heading_lvl: None,
            in_pre: false,
            pre_buf: String::new(),
            pre_line: 1,
            in_quote: false,
            quote_blocks: Vec::new(),
            quote_line: 1,
            list_stack: Vec::new(),
            list_items: Vec::new(),
            in_li: false,
            li_line: 1,
            in_table: false,
            table_line: 1,
            table_headers: Vec::new(),
            table_rows: Vec::new(),
            cur_row: Vec::new(),
            cur_row_is_header: false,
            in_cell: false,
            style_stack: vec![SpanStyle::default()],
        }
    }

    fn cur_style(&self) -> SpanStyle {
        self.style_stack.last().cloned().unwrap_or_default()
    }

    fn emit_block(&mut self, block: DocBlock) {
        if self.in_quote {
            self.quote_blocks.push(block);
        } else {
            self.blocks.push(block);
        }
    }

    fn trim_inline_buf(&mut self) -> Vec<DocSpan> {
        let mut spans = std::mem::take(&mut self.inline_buf);
        while let Some(first) = spans.first_mut() {
            let trimmed = first.text.trim_start();
            if trimmed.is_empty() {
                spans.remove(0);
            } else {
                first.text = trimmed.to_owned();
                break;
            }
        }
        while let Some(last) = spans.last_mut() {
            let trimmed = last.text.trim_end();
            if trimmed.is_empty() {
                spans.pop();
            } else {
                last.text = trimmed.to_owned();
                break;
            }
        }
        spans
    }

    fn flush_inline_as_paragraph(&mut self) {
        if self.in_cell || self.in_li || self.heading_lvl.is_some() {
            return;
        }
        let spans = self.trim_inline_buf();
        if !spans.is_empty() {
            self.emit_block(DocBlock::Paragraph {
                source_line: self.inline_line,
                spans,
            });
        }
    }

    fn flush_list(&mut self) {
        if !self.list_items.is_empty() {
            let items = std::mem::take(&mut self.list_items);
            self.emit_block(DocBlock::List { items });
        }
    }

    fn flush_li(&mut self) {
        if !self.in_li {
            return;
        }
        self.in_li = false;
        let spans = self.trim_inline_buf();
        if spans.is_empty() {
            return;
        }
        let depth = self.list_stack.len().saturating_sub(1).min(4) as u8;
        let (ordered, index) = if let Some((ord, idx)) = self.list_stack.last_mut() {
            let cur = *idx;
            *idx = idx.saturating_add(1);
            (*ord, cur)
        } else {
            (false, 1)
        };
        self.list_items.push(ListItem {
            depth,
            ordered,
            index,
            task: None,
            source_line: self.li_line,
            spans,
        });
    }

    fn flush_cell(&mut self) {
        if !self.in_cell {
            return;
        }
        self.in_cell = false;
        let spans = self.trim_inline_buf();
        self.cur_row.push(spans);
    }

    fn flush_row(&mut self) {
        self.flush_cell();
        if self.cur_row.is_empty() {
            return;
        }
        let row = std::mem::take(&mut self.cur_row);
        if self.cur_row_is_header && self.table_headers.is_empty() {
            self.table_headers = row;
        } else {
            self.table_rows.push(row);
        }
        self.cur_row_is_header = false;
    }

    fn flush_table(&mut self) {
        self.flush_row();
        if self.table_headers.is_empty() && self.table_rows.is_empty() {
            self.in_table = false;
            return;
        }
        let mut headers = std::mem::take(&mut self.table_headers);
        let mut rows = std::mem::take(&mut self.table_rows);
        if headers.is_empty() && !rows.is_empty() {
            headers = rows.remove(0);
        }
        let col_count = headers
            .len()
            .max(rows.iter().map(Vec::len).max().unwrap_or(0));
        headers.resize(col_count, Vec::new());
        for r in &mut rows {
            r.resize(col_count, Vec::new());
        }
        self.emit_block(DocBlock::Table {
            headers,
            alignments: vec![Align::Left; col_count],
            rows,
            source_line: self.table_line,
        });
        self.in_table = false;
    }

    fn push_text(&mut self, text: &str, line: usize) {
        if self.in_pre {
            self.pre_buf.push_str(&decode_html_entities(text));
            return;
        }
        let collapsed = collapse_ws(&decode_html_entities(text));
        if collapsed.is_empty() || (collapsed == " " && self.inline_buf.is_empty()) {
            return;
        }
        if self.inline_buf.is_empty() {
            self.inline_line = line;
        }
        self.inline_buf.push(DocSpan {
            text: collapsed,
            style: self.cur_style(),
        });
    }
}

/// Parses `.html`, `.htm`, and `.xhtml` files into a clean semantic `Document` AST.
pub fn parse_html_doc(text: &str) -> Document {
    if text.trim().is_empty() {
        return Document {
            format: DocFormat::Html,
            blocks: vec![DocBlock::Badge {
                label: DocFormat::Html.badge().to_owned(),
                ok: false,
                detail: "Empty document".to_owned(),
            }],
        };
    }

    let tokens = tokenize_xml_markup(text);
    let mut b = HtmlBuilder::new();
    let mut skip_stack: Vec<String> = Vec::new();
    let mut in_title = false;
    let mut title_buf = String::new();

    for tok in tokens {
        match tok {
            XmlToken::Decl { .. } | XmlToken::Comment { .. } => {}
            XmlToken::CData { raw, line } => {
                if skip_stack.is_empty() {
                    let inner = raw
                        .strip_prefix("<![CDATA[")
                        .and_then(|s| s.strip_suffix("]]>"))
                        .unwrap_or(&raw);
                    b.push_text(inner, line);
                }
            }
            XmlToken::Text { text: txt, line } => {
                if in_title {
                    title_buf.push_str(&txt);
                } else if skip_stack.is_empty() {
                    b.push_text(&txt, line);
                }
            }
            XmlToken::OpenTag {
                name,
                attrs,
                self_closing,
                line,
                ..
            } => {
                let tag = name.to_ascii_lowercase();
                if tag == "title" && !self_closing {
                    in_title = true;
                    title_buf.clear();
                    continue;
                }
                if is_skipped_container(&tag) {
                    if !self_closing {
                        skip_stack.push(tag);
                    }
                    continue;
                }
                if !skip_stack.is_empty() {
                    continue;
                }
                if let Some(lvl) = heading_level(&tag) {
                    b.flush_inline_as_paragraph();
                    b.flush_list();
                    b.heading_lvl = Some(lvl);
                    b.inline_line = line;
                    continue;
                }
                match tag.as_str() {
                    "br" => {
                        if !b.inline_buf.is_empty() {
                            b.inline_buf.push(DocSpan {
                                text: "\n".to_owned(),
                                style: b.cur_style(),
                            });
                        }
                    }
                    "hr" => {
                        b.flush_inline_as_paragraph();
                        b.flush_list();
                        b.emit_block(DocBlock::ThematicBreak);
                    }
                    "p" | "div" | "section" | "article" | "header" | "footer" | "main"
                    | "aside" | "nav" | "figure" | "figcaption" => {
                        b.flush_inline_as_paragraph();
                    }
                    "pre" => {
                        b.flush_inline_as_paragraph();
                        b.flush_list();
                        b.in_pre = true;
                        b.pre_buf.clear();
                        b.pre_line = line;
                    }
                    "blockquote" => {
                        b.flush_inline_as_paragraph();
                        b.flush_list();
                        b.in_quote = true;
                        b.quote_blocks.clear();
                        b.quote_line = line;
                    }
                    "ul" | "ol" => {
                        b.flush_inline_as_paragraph();
                        b.list_stack.push((tag == "ol", 1));
                    }
                    "li" => {
                        b.flush_li();
                        b.in_li = true;
                        b.li_line = line;
                    }
                    "table" => {
                        b.flush_inline_as_paragraph();
                        b.flush_list();
                        b.in_table = true;
                        b.table_line = line;
                        b.table_headers.clear();
                        b.table_rows.clear();
                        b.cur_row.clear();
                    }
                    "tr" if b.in_table => {
                        b.flush_row();
                        b.cur_row_is_header = false;
                    }
                    "th" | "td" if b.in_table => {
                        b.flush_cell();
                        if tag == "th" {
                            b.cur_row_is_header = true;
                        }
                        b.in_cell = true;
                        b.inline_line = line;
                    }
                    "strong" | "b" => {
                        let mut st = b.cur_style();
                        st.bold = true;
                        b.style_stack.push(st);
                    }
                    "em" | "i" => {
                        let mut st = b.cur_style();
                        st.italic = true;
                        b.style_stack.push(st);
                    }
                    "del" | "s" | "strike" => {
                        let mut st = b.cur_style();
                        st.strike = true;
                        b.style_stack.push(st);
                    }
                    "code" | "kbd" | "samp" if !b.in_pre => {
                        let mut st = b.cur_style();
                        st.code = true;
                        b.style_stack.push(st);
                    }
                    "a" => {
                        let mut st = b.cur_style();
                        if let Some(href) = find_attr(&attrs, "href") {
                            let decoded = decode_html_entities(href);
                            st.link_safe = is_safe_link(&decoded);
                            st.link = Some(decoded);
                        }
                        b.style_stack.push(st);
                    }
                    "img" => {
                        let alt = find_attr(&attrs, "alt").unwrap_or("").trim();
                        let label = if alt.is_empty() {
                            "[img]".to_owned()
                        } else {
                            format!("[img: {}]", decode_html_entities(alt))
                        };
                        let mut st = b.cur_style();
                        if let Some(src) = find_attr(&attrs, "src") {
                            let decoded = decode_html_entities(src);
                            st.link_safe = is_safe_link(&decoded);
                            st.link = Some(decoded);
                        }
                        if b.inline_buf.is_empty() {
                            b.inline_line = line;
                        }
                        b.inline_buf.push(DocSpan {
                            text: label,
                            style: st,
                        });
                    }
                    _ => {}
                }
            }
            XmlToken::CloseTag { name, .. } => {
                let tag = name.to_ascii_lowercase();
                if tag == "title" && in_title {
                    in_title = false;
                    let cleaned = collapse_ws(&decode_html_entities(&title_buf));
                    let t = cleaned.trim();
                    if !t.is_empty() {
                        b.title = Some(t.to_owned());
                    }
                    continue;
                }
                if let Some(last) = skip_stack.last() {
                    if *last == tag {
                        skip_stack.pop();
                    }
                    continue;
                }
                if !skip_stack.is_empty() {
                    continue;
                }
                if let Some(lvl) = heading_level(&tag) {
                    if b.heading_lvl == Some(lvl) {
                        b.heading_lvl = None;
                        let spans = b.trim_inline_buf();
                        if !spans.is_empty() {
                            b.emit_block(DocBlock::Heading {
                                level: lvl,
                                source_line: b.inline_line,
                                spans,
                            });
                        }
                    }
                    continue;
                }
                match tag.as_str() {
                    "p" | "div" | "section" | "article" | "header" | "footer" | "main"
                    | "aside" | "nav" | "figure" | "figcaption" => {
                        b.flush_inline_as_paragraph();
                    }
                    "pre" if b.in_pre => {
                        b.in_pre = false;
                        let code = b.pre_buf.trim_end_matches('\n').to_owned();
                        b.pre_buf.clear();
                        if !code.is_empty() {
                            b.emit_block(DocBlock::CodeBlock {
                                lang: String::new(),
                                code,
                                source_line: b.pre_line,
                            });
                        }
                    }
                    "blockquote" if b.in_quote => {
                        b.flush_inline_as_paragraph();
                        b.flush_list();
                        b.in_quote = false;
                        let inner = std::mem::take(&mut b.quote_blocks);
                        if !inner.is_empty() {
                            b.blocks.push(DocBlock::BlockQuote {
                                depth: 1,
                                blocks: inner,
                                source_line: b.quote_line,
                            });
                        }
                    }
                    "li" => b.flush_li(),
                    "ul" | "ol" => {
                        b.flush_li();
                        b.list_stack.pop();
                        if b.list_stack.is_empty() {
                            b.flush_list();
                        }
                    }
                    "th" | "td" if b.in_table => b.flush_cell(),
                    "tr" if b.in_table => b.flush_row(),
                    "table" if b.in_table => b.flush_table(),
                    "strong" | "b" | "em" | "i" | "del" | "s" | "strike" | "a" => {
                        if b.style_stack.len() > 1 {
                            b.style_stack.pop();
                        }
                    }
                    "code" | "kbd" | "samp" if !b.in_pre && b.style_stack.len() > 1 => {
                        b.style_stack.pop();
                    }
                    _ => {}
                }
            }
        }
    }

    b.flush_li();
    b.flush_list();
    if b.in_table {
        b.flush_table();
    }
    b.flush_inline_as_paragraph();

    let heading_count = b
        .blocks
        .iter()
        .filter(|blk| matches!(blk, DocBlock::Heading { .. }))
        .count();
    let detail = match &b.title {
        Some(t) if heading_count > 0 => format!("{t} · {heading_count} sections"),
        Some(t) => t.clone(),
        None if heading_count > 0 => format!("{heading_count} sections"),
        None => format!("{} blocks", b.blocks.len()),
    };

    let mut blocks = Vec::with_capacity(b.blocks.len() + 1);
    blocks.push(DocBlock::Badge {
        label: DocFormat::Html.badge().to_owned(),
        ok: true,
        detail,
    });
    blocks.extend(b.blocks);

    Document {
        format: DocFormat::Html,
        blocks,
    }
}
