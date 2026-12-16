//! CommonMark + GFM Markdown parser (tables, strikethrough, tasklists, YAML frontmatter,
//! GFM Callout Alerts, native Unicode math pre-processing, and Mermaid diagram cards).

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::core::reader::{
    push_text_with_autolinks, AlertKind, Align, DocBlock, DocFormat, DocSpan, Document, ListItem,
    SpanStyle,
};
use crate::core::security::is_safe_link;

fn build_newline_offsets(text: &str) -> Vec<usize> {
    text.as_bytes()
        .iter()
        .enumerate()
        .filter_map(|(idx, &b)| (b == b'\n').then_some(idx))
        .collect()
}

fn line_number_at(newline_offsets: &[usize], byte_offset: usize) -> usize {
    newline_offsets.partition_point(|&pos| pos < byte_offset) + 1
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
    let newline_offsets = build_newline_offsets(body);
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
        let src_line = line_number_at(&newline_offsets, range.start) + line_bias;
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
