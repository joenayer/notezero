//! Standardized Document Model powered by `pulldown-cmark` (CommonMark + GFM tables,
//! strikethrough, tasklists) plus GFM Callout Alerts, YAML Frontmatter, multi-format
//! auto-reader, task toggling, outline extraction, LLM paste cleaner, and HTML5 export.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::core::reader_formats::{
    extract_structured_outline, parse_config_doc, parse_csv_doc, parse_diff_doc,
    parse_env_config_doc, parse_json_doc, parse_log_doc, parse_xml_markup_doc,
};
use crate::core::security::is_safe_link;

pub use crate::core::checkbox::toggle_task_line;
pub use crate::core::reader_html::{
    document_plain_text, export_html, export_html_with_palette, format_cf_html,
    format_cf_html_with_palette,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocFormat {
    Markdown,
    Json,
    Csv,
    Tsv,
    Log,
    Diff,
    Yaml,
    Toml,
    EnvConfig,
    XmlMarkup,
    PlainText,
}

impl DocFormat {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Markdown => "MD",
            Self::Json => "JSON",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::Log => "LOG",
            Self::Diff => "DIFF",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::EnvConfig => "ENV",
            Self::XmlMarkup => "XML",
            Self::PlainText => "TXT",
        }
    }

    pub fn supports_reader_default(self) -> bool {
        !matches!(self, Self::PlainText)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AlertKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "NOTE",
            Self::Tip => "TIP",
            Self::Important => "IMPORTANT",
            Self::Warning => "WARNING",
            Self::Caution => "CAUTION",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Header,
    Hunk,
    Added,
    Removed,
    Context,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<String>,
    pub link_safe: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocSpan {
    pub text: String,
    pub style: SpanStyle,
}

impl DocSpan {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: SpanStyle::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub depth: u8,
    pub ordered: bool,
    pub index: u64,
    pub task: Option<bool>,
    pub source_line: usize,
    pub spans: Vec<DocSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocBlock {
    Heading {
        level: u8,
        source_line: usize,
        spans: Vec<DocSpan>,
    },
    Paragraph {
        source_line: usize,
        spans: Vec<DocSpan>,
    },
    CodeBlock {
        lang: String,
        code: String,
        source_line: usize,
    },
    BlockQuote {
        depth: u8,
        blocks: Vec<DocBlock>,
        source_line: usize,
    },
    Alert {
        kind: AlertKind,
        blocks: Vec<DocBlock>,
        source_line: usize,
    },
    List {
        items: Vec<ListItem>,
    },
    Table {
        headers: Vec<Vec<DocSpan>>,
        alignments: Vec<Align>,
        rows: Vec<Vec<Vec<DocSpan>>>,
        source_line: usize,
    },
    ThematicBreak,
    Frontmatter {
        entries: Vec<(String, String)>,
    },
    Badge {
        label: String,
        ok: bool,
        detail: String,
    },
    LogLine {
        level: String,
        text: String,
        source_line: usize,
    },
    DiffLine {
        kind: DiffLineKind,
        text: String,
        source_line: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub format: DocFormat,
    pub blocks: Vec<DocBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutlineEntry {
    pub level: u8,
    pub title: String,
    pub source_line: usize,
}

/// Detects the document format from an optional filename extension or content heuristics.
pub fn detect_format(filename: Option<&str>, text: &str) -> DocFormat {
    if let Some(name) = filename {
        let lower = name.to_ascii_lowercase();
        let base = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
        if base == ".env" || base.starts_with(".env.") {
            return DocFormat::EnvConfig;
        }
        if let Some((_, ext)) = base.rsplit_once('.') {
            match ext {
                "md" | "markdown" | "mdown" | "mkd" | "mdx" => return DocFormat::Markdown,
                "json" | "jsonl" | "ndjson" => return DocFormat::Json,
                "csv" => return DocFormat::Csv,
                "tsv" => return DocFormat::Tsv,
                "log" => return DocFormat::Log,
                "diff" | "patch" => return DocFormat::Diff,
                "yaml" | "yml" => return DocFormat::Yaml,
                "toml" => return DocFormat::Toml,
                "env" | "ini" | "conf" | "properties" | "cfg" => return DocFormat::EnvConfig,
                "xml" | "svg" | "csproj" | "plist" | "html" | "htm" => return DocFormat::XmlMarkup,
                _ => {}
            }
        }
    }
    let trimmed = text.trim_start();
    if trimmed.starts_with("diff --git ") || trimmed.starts_with("--- a/") {
        return DocFormat::Diff;
    }
    if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        return DocFormat::Json;
    }
    if trimmed.starts_with("<?xml")
        || trimmed.starts_with("<!DOCTYPE html")
        || trimmed.starts_with("<!doctype html")
        || trimmed.starts_with("<html")
        || trimmed.starts_with("<svg")
    {
        return DocFormat::XmlMarkup;
    }
    if trimmed.starts_with("# ") || trimmed.starts_with("---\n") || trimmed.starts_with("---\r\n") {
        return DocFormat::Markdown;
    }
    DocFormat::PlainText
}

/// Parses any supported document format into the standardized `Document` AST.
pub fn parse_document(text: &str, filename: Option<&str>) -> Document {
    match detect_format(filename, text) {
        DocFormat::Markdown => parse_markdown(text),
        DocFormat::Json => parse_json_doc(text),
        DocFormat::Csv => parse_csv_doc(text, ','),
        DocFormat::Tsv => parse_csv_doc(text, '\t'),
        DocFormat::Log => parse_log_doc(text),
        DocFormat::Diff => parse_diff_doc(text),
        DocFormat::Yaml => parse_config_doc(text, "yaml", DocFormat::Yaml),
        DocFormat::Toml => parse_config_doc(text, "toml", DocFormat::Toml),
        DocFormat::EnvConfig => parse_env_config_doc(text),
        DocFormat::XmlMarkup => parse_xml_markup_doc(text),
        DocFormat::PlainText => parse_plain_text(text),
    }
}

fn parse_plain_text(text: &str) -> Document {
    let mut blocks = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let mut spans = Vec::new();
        push_text_with_autolinks(&mut spans, line, &SpanStyle::default());
        blocks.push(DocBlock::Paragraph {
            source_line: idx + 1,
            spans,
        });
    }
    Document {
        format: DocFormat::PlainText,
        blocks,
    }
}

fn line_number_at(text: &str, byte_offset: usize) -> usize {
    let end = byte_offset.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

fn extract_frontmatter(text: &str) -> (Option<Vec<(String, String)>>, &str, usize) {
    let rest = if let Some(r) = text.strip_prefix("---\r\n") {
        r
    } else if let Some(r) = text.strip_prefix("---\n") {
        r
    } else {
        return (None, text, 0);
    };

    let mut entries = Vec::new();
    let mut offset = 0;
    let mut lines_consumed = 1;
    for line in rest.split_inclusive('\n') {
        lines_consumed += 1;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        offset += line.len();
        if trimmed == "---" || trimmed == "..." {
            if entries.is_empty() {
                return (None, text, 0);
            }
            return (Some(entries), &rest[offset..], lines_consumed);
        }
        let clean = trimmed.trim();
        if clean.is_empty() || clean.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = clean.split_once(':') {
            entries.push((k.trim().to_owned(), v.trim().trim_matches('"').to_owned()));
        } else {
            return (None, text, 0);
        }
    }
    (None, text, 0)
}

/// Parses CommonMark + GFM Markdown (with YAML frontmatter and GFM Callout Alerts).
pub fn parse_markdown(text: &str) -> Document {
    let mut blocks = Vec::new();
    let (frontmatter, body, line_bias) = extract_frontmatter(text);
    if let Some(entries) = frontmatter {
        blocks.push(DocBlock::Frontmatter { entries });
    }

    let processed_body = crate::core::reader_math::preprocess_markdown_math(body);
    let body = processed_body.as_str();
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let parser = Parser::new_ext(body, opts).into_offset_iter();

    let mut style = SpanStyle::default();
    let mut current_spans: Vec<DocSpan> = Vec::new();
    let mut heading_level: Option<(u8, usize)> = None;
    let mut para_line: Option<usize> = None;
    let mut html_block_line: Option<usize> = None;
    let mut code_block: Option<(String, String, usize)> = None;

    // Quote nesting stack: each frame holds (blocks, source_line)
    let mut quote_stack: Vec<(Vec<DocBlock>, usize)> = Vec::new();
    // List stack: each frame holds (ordered, next_index)
    let mut list_stack: Vec<(bool, u64)> = Vec::new();
    let mut list_items: Vec<ListItem> = Vec::new();
    let mut active_item: Option<ListItem> = None;

    // Table state
    let mut table_state: Option<TableBuilder> = None;

    let push_block = |blk: DocBlock,
                      quote_stack: &mut Vec<(Vec<DocBlock>, usize)>,
                      top_blocks: &mut Vec<DocBlock>| {
        if let Some((q_blocks, _)) = quote_stack.last_mut() {
            q_blocks.push(blk);
        } else {
            top_blocks.push(blk);
        }
    };

    for (event, range) in parser {
        let src_line = line_number_at(body, range.start) + line_bias;
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level, .. } => {
                    let lvl = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    heading_level = Some((lvl, src_line));
                    current_spans.clear();
                }
                Tag::Paragraph => {
                    if active_item.is_none() {
                        para_line = Some(src_line);
                        current_spans.clear();
                    }
                }
                Tag::HtmlBlock => {
                    if active_item.is_none() {
                        html_block_line = Some(src_line);
                        current_spans.clear();
                    }
                }
                Tag::CodeBlock(kind) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => {
                            l.split_whitespace().next().unwrap_or("").to_owned()
                        }
                        CodeBlockKind::Indented => String::new(),
                    };
                    code_block = Some((lang, String::new(), src_line));
                }
                Tag::BlockQuote(_) => {
                    quote_stack.push((Vec::new(), src_line));
                }
                Tag::List(start_num) => {
                    if let Some(mut item) = active_item.take() {
                        item.spans.append(&mut current_spans);
                        list_items.push(item);
                    }
                    match start_num {
                        Some(n) => list_stack.push((true, n)),
                        None => list_stack.push((false, 0)),
                    }
                }
                Tag::Item => {
                    let depth = list_stack.len().saturating_sub(1) as u8;
                    let (ordered, idx) = if let Some((ord, next_idx)) = list_stack.last_mut() {
                        let cur = *next_idx;
                        if *ord {
                            *next_idx += 1;
                        }
                        (*ord, cur)
                    } else {
                        (false, 0)
                    };
                    active_item = Some(ListItem {
                        depth,
                        ordered,
                        index: idx,
                        task: None,
                        source_line: src_line,
                        spans: Vec::new(),
                    });
                    current_spans.clear();
                }
                Tag::Table(aligns) => {
                    let alignments = aligns
                        .into_iter()
                        .map(|a| match a {
                            Alignment::Center => Align::Center,
                            Alignment::Right => Align::Right,
                            Alignment::Left | Alignment::None => Align::Left,
                        })
                        .collect();
                    table_state = Some(TableBuilder {
                        alignments,
                        headers: Vec::new(),
                        rows: Vec::new(),
                        current_row: Vec::new(),
                        in_head: false,
                        source_line: src_line,
                    });
                }
                Tag::TableHead => {
                    if let Some(tb) = table_state.as_mut() {
                        tb.in_head = true;
                        tb.current_row.clear();
                    }
                }
                Tag::TableRow => {
                    if let Some(tb) = table_state.as_mut() {
                        tb.in_head = false;
                        tb.current_row.clear();
                    }
                }
                Tag::TableCell => {
                    current_spans.clear();
                }
                Tag::Strong => style.bold = true,
                Tag::Emphasis => style.italic = true,
                Tag::Strikethrough => style.strike = true,
                Tag::Link { dest_url, .. } => {
                    let url = dest_url.into_string();
                    style.link_safe = is_safe_link(&url);
                    style.link = Some(url);
                }
                Tag::Image { dest_url, .. } => {
                    let url = dest_url.into_string();
                    style.link_safe = is_safe_link(&url);
                    style.link = Some(url);
                }
                _ => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::Heading(_) => {
                    if let Some((level, line)) = heading_level.take() {
                        let spans = std::mem::take(&mut current_spans);
                        push_block(
                            DocBlock::Heading {
                                level,
                                source_line: line,
                                spans,
                            },
                            &mut quote_stack,
                            &mut blocks,
                        );
                    }
                }
                TagEnd::Paragraph => {
                    if let Some(item) = active_item.as_mut() {
                        if !item.spans.is_empty() && !current_spans.is_empty() {
                            item.spans.push(DocSpan::plain(" "));
                        }
                        item.spans.append(&mut current_spans);
                    } else if let Some(line) = para_line.take() {
                        let spans = std::mem::take(&mut current_spans);
                        push_block(
                            DocBlock::Paragraph {
                                source_line: line,
                                spans,
                            },
                            &mut quote_stack,
                            &mut blocks,
                        );
                    }
                }
                TagEnd::HtmlBlock => {
                    if let Some(last) = current_spans.last_mut() {
                        let trimmed = last.text.trim_end_matches(['\r', '\n']);
                        if trimmed.len() != last.text.len() {
                            last.text = trimmed.to_owned();
                        }
                    }
                    while current_spans.last().is_some_and(|s| s.text.is_empty()) {
                        current_spans.pop();
                    }
                    if let Some(item) = active_item.as_mut() {
                        if !item.spans.is_empty() && !current_spans.is_empty() {
                            item.spans.push(DocSpan::plain(" "));
                        }
                        item.spans.append(&mut current_spans);
                    } else if let Some(line) = html_block_line.take() {
                        let spans = std::mem::take(&mut current_spans);
                        if !spans.is_empty() {
                            push_block(
                                DocBlock::Paragraph {
                                    source_line: line,
                                    spans,
                                },
                                &mut quote_stack,
                                &mut blocks,
                            );
                        }
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some((lang, code, line)) = code_block.take() {
                        let blk = if lang.eq_ignore_ascii_case("mermaid") {
                            crate::core::reader_math::parse_mermaid_card(&code, line)
                        } else {
                            DocBlock::CodeBlock {
                                lang,
                                code,
                                source_line: line,
                            }
                        };
                        push_block(blk, &mut quote_stack, &mut blocks);
                    }
                }
                TagEnd::BlockQuote(_) => {
                    if let Some((q_blocks, line)) = quote_stack.pop() {
                        let depth = (quote_stack.len() + 1) as u8;
                        let blk = maybe_convert_alert(q_blocks, depth, line);
                        push_block(blk, &mut quote_stack, &mut blocks);
                    }
                }
                TagEnd::Item => {
                    if let Some(mut item) = active_item.take() {
                        item.spans.append(&mut current_spans);
                        list_items.push(item);
                    }
                }
                TagEnd::List(_) => {
                    list_stack.pop();
                    if list_stack.is_empty() && !list_items.is_empty() {
                        let items = std::mem::take(&mut list_items);
                        push_block(DocBlock::List { items }, &mut quote_stack, &mut blocks);
                    }
                }
                TagEnd::TableCell => {
                    if let Some(tb) = table_state.as_mut() {
                        tb.current_row.push(std::mem::take(&mut current_spans));
                    }
                }
                TagEnd::TableHead => {
                    if let Some(tb) = table_state.as_mut() {
                        tb.headers = std::mem::take(&mut tb.current_row);
                        tb.in_head = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(tb) = table_state.as_mut() {
                        let row = std::mem::take(&mut tb.current_row);
                        if !row.is_empty() {
                            tb.rows.push(row);
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(tb) = table_state.take() {
                        push_block(
                            DocBlock::Table {
                                headers: tb.headers,
                                alignments: tb.alignments,
                                rows: tb.rows,
                                source_line: tb.source_line,
                            },
                            &mut quote_stack,
                            &mut blocks,
                        );
                    }
                }
                TagEnd::Strong => style.bold = false,
                TagEnd::Emphasis => style.italic = false,
                TagEnd::Strikethrough => style.strike = false,
                TagEnd::Link | TagEnd::Image => {
                    style.link = None;
                    style.link_safe = false;
                }
                _ => {}
            },
            Event::Text(t) => {
                if let Some((_, ref mut code, _)) = code_block {
                    code.push_str(&t);
                } else if style.link.is_some() {
                    current_spans.push(DocSpan {
                        text: t.into_string(),
                        style: style.clone(),
                    });
                } else {
                    push_text_with_autolinks(&mut current_spans, &t, &style);
                }
            }
            Event::Code(c) => {
                let mut code_style = style.clone();
                code_style.code = true;
                current_spans.push(DocSpan {
                    text: c.into_string(),
                    style: code_style,
                });
            }
            Event::Html(h) | Event::InlineHtml(h) => {
                // Treat raw HTML strictly as escaped plain text (never executable HTML).
                current_spans.push(DocSpan {
                    text: h.into_string(),
                    style: style.clone(),
                });
            }
            Event::SoftBreak => {
                current_spans.push(DocSpan {
                    text: " ".to_owned(),
                    style: style.clone(),
                });
            }
            Event::HardBreak => {
                current_spans.push(DocSpan {
                    text: "\n".to_owned(),
                    style: style.clone(),
                });
            }
            Event::Rule => {
                push_block(DocBlock::ThematicBreak, &mut quote_stack, &mut blocks);
            }
            Event::TaskListMarker(checked) => {
                if let Some(item) = active_item.as_mut() {
                    item.task = Some(checked);
                }
            }
            _ => {}
        }
    }

    Document {
        format: DocFormat::Markdown,
        blocks,
    }
}

struct TableBuilder {
    alignments: Vec<Align>,
    headers: Vec<Vec<DocSpan>>,
    rows: Vec<Vec<Vec<DocSpan>>>,
    current_row: Vec<Vec<DocSpan>>,
    in_head: bool,
    source_line: usize,
}

fn maybe_convert_alert(mut q_blocks: Vec<DocBlock>, depth: u8, source_line: usize) -> DocBlock {
    if depth == 1 {
        if let Some(DocBlock::Paragraph { spans, .. }) = q_blocks.first_mut() {
            coalesce_spans(spans);
            if let Some(first) = spans.first_mut() {
                let trimmed = first.text.trim_start();
                let alerts: [(&str, AlertKind); 5] = [
                    ("[!NOTE]", AlertKind::Note),
                    ("[!TIP]", AlertKind::Tip),
                    ("[!IMPORTANT]", AlertKind::Important),
                    ("[!WARNING]", AlertKind::Warning),
                    ("[!CAUTION]", AlertKind::Caution),
                ];
                for (marker, kind) in alerts {
                    if let Some(after) = trimmed.strip_prefix(marker) {
                        first.text = after.trim_start().to_owned();
                        if first.text.is_empty() {
                            spans.remove(0);
                        }
                        if spans.is_empty() {
                            q_blocks.remove(0);
                        }
                        return DocBlock::Alert {
                            kind,
                            blocks: q_blocks,
                            source_line,
                        };
                    }
                }
            }
        }
    }
    DocBlock::BlockQuote {
        depth,
        blocks: q_blocks,
        source_line,
    }
}

fn coalesce_spans(spans: &mut Vec<DocSpan>) {
    if spans.len() < 2 {
        return;
    }
    let mut merged: Vec<DocSpan> = Vec::with_capacity(spans.len());
    for span in spans.drain(..) {
        if let Some(last) = merged.last_mut() {
            if last.style == span.style {
                last.text.push_str(&span.text);
                continue;
            }
        }
        merged.push(span);
    }
    *spans = merged;
}

pub(crate) fn push_text_with_autolinks(out: &mut Vec<DocSpan>, text: &str, base: &SpanStyle) {
    let mut rest = text;
    while !rest.is_empty() {
        let next_https = rest.find("https://");
        let next_http = rest.find("http://");
        let start = match (next_https, next_http) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(idx) = start else {
            out.push(DocSpan {
                text: rest.to_owned(),
                style: base.clone(),
            });
            break;
        };
        if idx > 0 {
            out.push(DocSpan {
                text: rest[..idx].to_owned(),
                style: base.clone(),
            });
        }
        let candidate = &rest[idx..];
        let mut end = candidate
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .unwrap_or(candidate.len());
        while end > 0
            && matches!(
                candidate.as_bytes()[end - 1],
                b'.' | b',' | b';' | b')' | b']'
            )
        {
            end -= 1;
        }
        let url = &candidate[..end];
        let mut link_style = base.clone();
        link_style.link_safe = is_safe_link(url);
        link_style.link = Some(url.to_owned());
        out.push(DocSpan {
            text: url.to_owned(),
            style: link_style,
        });
        rest = &candidate[end..];
    }
}

/// Extracts headings (`#`–`######`) from Markdown documents, or section/key anchors
/// for structured formats (JSON, YAML, TOML, Diff, CSV/TSV) for the Outline sidebar.
pub fn extract_outline(doc: &Document) -> Vec<OutlineEntry> {
    let mut entries = Vec::new();
    for block in &doc.blocks {
        if let DocBlock::Heading {
            level,
            source_line,
            spans,
        } = block
        {
            let title: String = spans.iter().map(|s| s.text.as_str()).collect();
            let trimmed = title.trim();
            if !trimmed.is_empty() {
                entries.push(OutlineEntry {
                    level: *level,
                    title: trimmed.to_owned(),
                    source_line: *source_line,
                });
            }
        }
    }
    if entries.is_empty() && doc.format != DocFormat::Markdown {
        extract_structured_outline(doc, &mut entries);
    }
    entries
}

/// Unescapes literal `\n`, `\r\n`, `\t`, and `\"` sequences commonly pasted from JSON/LLM output.
pub fn clean_llm_paste(text: &str) -> String {
    let escaped_newlines = text.matches("\\n").count();
    let real_newlines = text.bytes().filter(|&b| b == b'\n').count();
    let looks_like_win_path = text.len() >= 3
        && text.as_bytes()[0].is_ascii_alphabetic()
        && text.as_bytes()[1] == b':'
        && text.as_bytes()[2] == b'\\';
    if looks_like_win_path && escaped_newlines < 2 {
        return text.to_owned();
    }
    if escaped_newlines == 0 || (real_newlines > 0 && escaped_newlines < 2) {
        return text.to_owned();
    }

    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some('n') => {
                    chars.next();
                    out.push('\n');
                }
                Some('r') => {
                    chars.next();
                    if chars.peek() == Some(&'\\') {
                        // Leave paired \r\n handled by next iteration
                    }
                }
                Some('t') => {
                    chars.next();
                    out.push('\t');
                }
                Some('"') => {
                    chars.next();
                    out.push('"');
                }
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                _ => out.push(ch),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Flattens `DocSpan` slices into plain text (useful for layout measurement and tests).
pub fn spans_plain_text(spans: &[DocSpan]) -> String {
    let mut out = String::new();
    for s in spans {
        out.push_str(&s.text);
    }
    out
}
