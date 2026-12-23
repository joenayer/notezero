//! Pure-Rust zero-dependency CommonMark + GFM Markdown parser (tables, strikethrough,
//! tasklists, YAML frontmatter, GFM Callout Alerts, native Unicode math, and Mermaid cards).

use crate::core::reader::{DocBlock, DocFormat, DocSpan, Document, ListItem, SpanStyle};
use crate::core::reader_md_inline::{normalize_ref_label, parse_inlines};

const MAX_QUOTE_DEPTH: u8 = 32;
pub(crate) use crate::core::reader_md_tables::extract_frontmatter;
use crate::core::reader_md_tables::{
    append_footnote_blocks, extract_footnotes, maybe_convert_alert, parse_table_delimiter,
    split_table_cells, unescape_url,
};

/// Parses CommonMark + GFM Markdown (with YAML frontmatter and GFM Callout Alerts).
pub fn parse_markdown(text: &str) -> Document {
    let mut blocks = Vec::new();
    let (frontmatter, body, line_bias) = extract_frontmatter(text);
    if let Some(entries) = frontmatter {
        blocks.push(DocBlock::Frontmatter { entries });
    }
    let processed_body = crate::core::reader_math::preprocess_inline_math_only(body);
    let lines: Vec<&str> = processed_body
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let (content_lines, footnotes) = extract_footnotes(&lines);
    let defs = collect_link_defs(&content_lines);
    let mut body_blocks = parse_blocks(&content_lines, line_bias, &defs, 0);
    append_footnote_blocks(&footnotes, &defs, &mut body_blocks);
    blocks.append(&mut body_blocks);
    Document {
        format: DocFormat::Markdown,
        blocks,
    }
}

/// Parses a single pre-sliced Markdown chunk (used by `IncrementalReaderCache`).
pub(crate) fn parse_markdown_body_slice(
    body: &str,
    line_bias: usize,
    defs: &[(String, String)],
) -> Vec<DocBlock> {
    let processed_body = crate::core::reader_math::preprocess_inline_math_only(body);
    let lines: Vec<&str> = processed_body
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    parse_blocks(&lines, line_bias, defs, 0)
}

/// Scans top-level `[label]: url` link reference definitions outside fenced code blocks.
pub(crate) fn collect_link_defs(lines: &[&str]) -> Vec<(String, String)> {
    let mut defs: Vec<(String, String)> = Vec::new();
    let mut in_fence: Option<(u8, usize)> = None;
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        if let Some((fc, flen)) = in_fence {
            if is_closing_fence(line, fc, flen) {
                in_fence = None;
            }
            i += 1;
            continue;
        }
        if let Some((fc, flen, _)) = parse_opening_fence(line) {
            in_fence = Some((fc, flen));
            i += 1;
            continue;
        }
        if let Some((label, url, consumed)) = parse_link_def_at(lines, i) {
            if !defs.iter().any(|(k, _)| k == &label) {
                defs.push((label, url));
            }
            i += consumed;
            continue;
        }
        i += 1;
    }
    defs
}

fn parse_link_def_url(after: &str) -> Option<String> {
    let raw = if let Some(inner) = after.strip_prefix('<') {
        let end = inner.find('>')?;
        &inner[..end]
    } else {
        after.split_whitespace().next()?
    };
    if raw.is_empty() {
        return None;
    }
    Some(unescape_url(raw))
}

pub(crate) fn parse_link_def_at(lines: &[&str], idx: usize) -> Option<(String, String, usize)> {
    let (_, rest) = strip_up_to_3_spaces(lines[idx])?;
    let rest = rest.strip_prefix('[')?;
    if rest.starts_with('^') {
        return None;
    }
    let close = rest.find("]:")?;
    let raw_label = &rest[..close];
    if raw_label.trim().is_empty() || raw_label.contains('[') {
        return None;
    }
    let key = normalize_ref_label(raw_label);
    if key.is_empty() {
        return None;
    }
    let after = rest[close + 2..].trim();
    if !after.is_empty() {
        return Some((key, parse_link_def_url(after)?, 1));
    }
    if idx + 1 < lines.len() {
        let next = lines[idx + 1].trim();
        if !next.is_empty() && !next.starts_with('[') {
            return Some((key, parse_link_def_url(next)?, 2));
        }
    }
    None
}

fn strip_up_to_3_spaces(line: &str) -> Option<(usize, &str)> {
    let bytes = line.as_bytes();
    let mut n = 0usize;
    while n < bytes.len() && bytes[n] == b' ' {
        n += 1;
    }
    if n >= 4 {
        return None;
    }
    Some((n, &line[n..]))
}

pub(crate) fn parse_opening_fence(line: &str) -> Option<(u8, usize, String)> {
    let (_, rest) = strip_up_to_3_spaces(line)?;
    let bytes = rest.as_bytes();
    let fc = *bytes.first()?;
    if fc != b'`' && fc != b'~' {
        return None;
    }
    let mut flen = 0usize;
    while flen < bytes.len() && bytes[flen] == fc {
        flen += 1;
    }
    if flen < 3 {
        return None;
    }
    let info = rest[flen..].trim();
    if fc == b'`' && info.contains('`') {
        return None;
    }
    let lang = info.split_whitespace().next().unwrap_or("").to_owned();
    Some((fc, flen, lang))
}

pub(crate) fn is_closing_fence(line: &str, fc: u8, min_len: usize) -> bool {
    let Some((_, rest)) = strip_up_to_3_spaces(line) else {
        return false;
    };
    let bytes = rest.as_bytes();
    let mut flen = 0usize;
    while flen < bytes.len() && bytes[flen] == fc {
        flen += 1;
    }
    flen >= min_len && rest[flen..].trim().is_empty()
}

pub(crate) fn parse_atx_heading(line: &str) -> Option<(u8, &str)> {
    let (_, rest) = strip_up_to_3_spaces(line)?;
    let bytes = rest.as_bytes();
    let mut level = 0usize;
    while level < bytes.len() && level < 6 && bytes[level] == b'#' {
        level += 1;
    }
    if level == 0 {
        return None;
    }
    if level < bytes.len() && !matches!(bytes[level], b' ' | b'\t') {
        return None;
    }
    let mut content = rest[level..].trim();
    let trimmed_end = content.trim_end_matches('#');
    if trimmed_end.len() < content.len()
        && (trimmed_end.is_empty() || trimmed_end.ends_with([' ', '\t']))
    {
        content = trimmed_end.trim_end();
    }
    Some((level as u8, content))
}

fn is_thematic_break(line: &str) -> bool {
    let Some((_, rest)) = strip_up_to_3_spaces(line) else {
        return false;
    };
    let mut marker: Option<u8> = None;
    let mut count = 0usize;
    for b in rest.bytes() {
        if matches!(b, b' ' | b'\t') {
            continue;
        }
        if !matches!(b, b'-' | b'*' | b'_') {
            return false;
        }
        match marker {
            None => {
                marker = Some(b);
                count = 1;
            }
            Some(m) if m == b => count += 1,
            _ => return false,
        }
    }
    count >= 3
}

pub(crate) fn parse_setext_underline(line: &str) -> Option<u8> {
    let (_, rest) = strip_up_to_3_spaces(line)?;
    let trimmed = rest.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    let first = trimmed.as_bytes()[0];
    if (first == b'=' || first == b'-') && trimmed.bytes().all(|b| b == first) {
        Some(if first == b'=' { 1 } else { 2 })
    } else {
        None
    }
}

fn is_blockquote_line(line: &str) -> bool {
    strip_up_to_3_spaces(line).is_some_and(|(_, r)| r.starts_with('>'))
}

fn strip_blockquote_prefix(line: &str) -> &str {
    let Some((_, rest)) = strip_up_to_3_spaces(line) else {
        return line;
    };
    if let Some(after) = rest.strip_prefix('>') {
        after.strip_prefix(' ').unwrap_or(after)
    } else {
        line
    }
}

pub(crate) struct ParsedListMarker<'a> {
    indent: usize,
    ordered: bool,
    index: u64,
    task: Option<bool>,
    content: &'a str,
}

pub(crate) fn parse_list_marker(line: &str) -> Option<ParsedListMarker<'_>> {
    let bytes = line.as_bytes();
    let mut indent = 0usize;
    while indent < bytes.len() && bytes[indent] == b' ' {
        indent += 1;
    }
    let rest = &line[indent..];
    let rbytes = rest.as_bytes();
    if rbytes.len() >= 2
        && matches!(rbytes[0], b'-' | b'*' | b'+')
        && matches!(rbytes[1], b' ' | b'\t')
    {
        let (task, content) = parse_task_prefix(rest[2..].trim_start());
        return Some(ParsedListMarker {
            indent,
            ordered: false,
            index: 0,
            task,
            content,
        });
    }
    let mut d = 0usize;
    while d < rbytes.len() && d < 9 && rbytes[d].is_ascii_digit() {
        d += 1;
    }
    if d > 0
        && d + 1 < rbytes.len()
        && matches!(rbytes[d], b'.' | b')')
        && matches!(rbytes[d + 1], b' ' | b'\t')
    {
        let idx = rest[..d].parse::<u64>().unwrap_or(1);
        let (task, content) = parse_task_prefix(rest[d + 2..].trim_start());
        return Some(ParsedListMarker {
            indent,
            ordered: true,
            index: idx,
            task,
            content,
        });
    }
    None
}

fn parse_task_prefix(s: &str) -> (Option<bool>, &str) {
    if let Some(after) = s.strip_prefix("[ ] ") {
        (Some(false), after)
    } else if let Some(after) = s.strip_prefix("[x] ").or_else(|| s.strip_prefix("[X] ")) {
        (Some(true), after)
    } else if s == "[ ]" {
        (Some(false), "")
    } else if s == "[x]" || s == "[X]" {
        (Some(true), "")
    } else {
        (None, s)
    }
}

pub(crate) fn is_indented_code(line: &str) -> bool {
    line.starts_with("    ") || line.starts_with('\t')
}

fn strip_indent_4(line: &str) -> &str {
    if let Some(rest) = line.strip_prefix("    ") {
        rest
    } else if let Some(rest) = line.strip_prefix('\t') {
        rest
    } else {
        line.trim_start()
    }
}

fn interrupts_paragraph(line: &str) -> bool {
    line.trim().is_empty()
        || parse_opening_fence(line).is_some()
        || parse_atx_heading(line).is_some()
        || is_blockquote_line(line)
        || is_thematic_break(line)
        || parse_list_marker(line).is_some()
}

fn parse_blocks(
    lines: &[&str],
    line_bias: usize,
    defs: &[(String, String)],
    quote_depth: u8,
) -> Vec<DocBlock> {
    let mut blocks = Vec::new();
    let mut i = 0usize;
    let total = lines.len();

    while i < total {
        let line = lines[i];
        let src_line = i + 1 + line_bias;

        if line.trim().is_empty() {
            i += 1;
            continue;
        }
        // Link reference definition (consumed, not emitted)
        if let Some((_, _, consumed)) = parse_link_def_at(lines, i) {
            i += consumed;
            continue;
        }
        // Fenced code block
        if let Some((fc, flen, lang)) = parse_opening_fence(line) {
            i += 1;
            let mut code = String::new();
            while i < total && !is_closing_fence(lines[i], fc, flen) {
                code.push_str(lines[i]);
                code.push('\n');
                i += 1;
            }
            if i < total {
                i += 1;
            }
            let blk = if lang.eq_ignore_ascii_case("mermaid") {
                crate::core::reader_math::parse_mermaid_card(&code, src_line)
            } else {
                DocBlock::CodeBlock {
                    lang,
                    code,
                    source_line: src_line,
                }
            };
            blocks.push(blk);
            continue;
        }
        // Display LaTeX math block (`$$...$$`)
        if let Some((blk, next_i)) =
            crate::core::reader_math::parse_display_math_block(lines, i, src_line)
        {
            blocks.push(blk);
            i = next_i;
            continue;
        }
        // ATX Heading
        if let Some((level, content)) = parse_atx_heading(line) {
            let mut spans = Vec::new();
            parse_inlines(content, defs, &SpanStyle::default(), &mut spans);
            blocks.push(DocBlock::Heading {
                level,
                source_line: src_line,
                spans,
            });
            i += 1;
            continue;
        }
        // Thematic break
        if is_thematic_break(line) {
            blocks.push(DocBlock::ThematicBreak);
            i += 1;
            continue;
        }
        // Blockquote / GFM Alert
        if is_blockquote_line(line) {
            let mut q_lines = Vec::new();
            while i < total && is_blockquote_line(lines[i]) {
                q_lines.push(strip_blockquote_prefix(lines[i]));
                i += 1;
            }
            if quote_depth >= MAX_QUOTE_DEPTH {
                let joined = q_lines.join("\n");
                let mut spans = Vec::new();
                parse_inlines(&joined, defs, &SpanStyle::default(), &mut spans);
                if !spans.is_empty() {
                    blocks.push(DocBlock::Paragraph {
                        source_line: src_line,
                        spans,
                    });
                }
                continue;
            }
            let inner = parse_blocks(&q_lines, src_line.saturating_sub(1), defs, quote_depth + 1);
            blocks.push(maybe_convert_alert(inner, quote_depth + 1, src_line));
            continue;
        }
        // GFM Table (header + delimiter row)
        if i + 1 < total && line.contains('|') {
            if let Some(alignments) = parse_table_delimiter(lines[i + 1]) {
                let header_cells = split_table_cells(line);
                if header_cells.len() == alignments.len() {
                    let col_count = alignments.len();
                    let headers: Vec<Vec<DocSpan>> = header_cells
                        .into_iter()
                        .map(|c| {
                            let mut sp = Vec::new();
                            parse_inlines(&c, defs, &SpanStyle::default(), &mut sp);
                            sp
                        })
                        .collect();
                    i += 2;
                    let mut rows = Vec::new();
                    while i < total && !lines[i].trim().is_empty() && lines[i].contains('|') {
                        if parse_atx_heading(lines[i]).is_some()
                            || parse_opening_fence(lines[i]).is_some()
                            || is_blockquote_line(lines[i])
                        {
                            break;
                        }
                        let mut raw_cells = split_table_cells(lines[i]);
                        raw_cells.resize(col_count, String::new());
                        raw_cells.truncate(col_count);
                        let row: Vec<Vec<DocSpan>> = raw_cells
                            .into_iter()
                            .map(|c| {
                                let mut sp = Vec::new();
                                parse_inlines(&c, defs, &SpanStyle::default(), &mut sp);
                                sp
                            })
                            .collect();
                        rows.push(row);
                        i += 1;
                    }
                    blocks.push(DocBlock::Table {
                        headers,
                        alignments,
                        rows,
                        source_line: src_line,
                    });
                    continue;
                }
            }
        }
        // List (unordered / ordered / tasklist / nested)
        if parse_list_marker(line).is_some() {
            let mut items: Vec<ListItem> = Vec::new();
            let mut indent_levels: Vec<usize> = Vec::new();
            while i < total {
                if let Some(marker) = parse_list_marker(lines[i]) {
                    while indent_levels.last().is_some_and(|&ind| ind > marker.indent) {
                        indent_levels.pop();
                    }
                    if indent_levels.last().is_none_or(|&ind| ind < marker.indent) {
                        indent_levels.push(marker.indent);
                    }
                    let depth = indent_levels.len().saturating_sub(1) as u8;
                    let item_line = i + 1 + line_bias;
                    let mut text = marker.content.to_owned();
                    i += 1;
                    while i < total
                        && !lines[i].trim().is_empty()
                        && parse_list_marker(lines[i]).is_none()
                        && parse_atx_heading(lines[i]).is_none()
                        && parse_opening_fence(lines[i]).is_none()
                        && !is_thematic_break(lines[i])
                        && !is_blockquote_line(lines[i])
                    {
                        text.push('\n');
                        text.push_str(lines[i].trim_start());
                        i += 1;
                    }
                    let mut spans = Vec::new();
                    parse_inlines(&text, defs, &SpanStyle::default(), &mut spans);
                    items.push(ListItem {
                        depth,
                        ordered: marker.ordered,
                        index: marker.index,
                        task: marker.task,
                        source_line: item_line,
                        spans,
                    });
                } else if lines[i].trim().is_empty()
                    && i + 1 < total
                    && parse_list_marker(lines[i + 1]).is_some()
                {
                    i += 1;
                } else {
                    break;
                }
            }
            if !items.is_empty() {
                blocks.push(DocBlock::List { items });
            }
            continue;
        }
        // Indented code block
        if is_indented_code(line) {
            let mut code = String::new();
            while i < total && (is_indented_code(lines[i]) || lines[i].trim().is_empty()) {
                if lines[i].trim().is_empty() {
                    if i + 1 < total && is_indented_code(lines[i + 1]) {
                        code.push('\n');
                        i += 1;
                    } else {
                        break;
                    }
                } else {
                    code.push_str(strip_indent_4(lines[i]));
                    code.push('\n');
                    i += 1;
                }
            }
            blocks.push(DocBlock::CodeBlock {
                lang: String::new(),
                code,
                source_line: src_line,
            });
            continue;
        }
        // Paragraph or Setext Heading
        let mut para_lines: Vec<&str> = vec![line.trim_start()];
        i += 1;
        let mut setext_level: Option<u8> = None;
        while i < total {
            if let Some(lvl) = parse_setext_underline(lines[i]) {
                setext_level = Some(lvl);
                i += 1;
                break;
            }
            if interrupts_paragraph(lines[i])
                || (lines[i].contains('|')
                    && i + 1 < total
                    && parse_table_delimiter(lines[i + 1]).is_some())
            {
                break;
            }
            para_lines.push(lines[i].trim_start());
            i += 1;
        }
        let joined = para_lines.join("\n");
        let mut spans = Vec::new();
        parse_inlines(&joined, defs, &SpanStyle::default(), &mut spans);
        if let Some(level) = setext_level {
            blocks.push(DocBlock::Heading {
                level,
                source_line: src_line,
                spans,
            });
        } else if !spans.is_empty() {
            blocks.push(DocBlock::Paragraph {
                source_line: src_line,
                spans,
            });
        }
    }
    blocks
}
