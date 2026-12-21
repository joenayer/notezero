//! Markdown frontmatter, GFM Callout Alert, and GFM table helper parsers.

use crate::core::reader::{AlertKind, Align, DocBlock, DocSpan, SpanStyle};

pub(crate) fn extract_frontmatter(text: &str) -> (Option<Vec<(String, String)>>, &str, usize) {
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
        if let Some(item) = clean.strip_prefix("- ") {
            if let Some((_, last_val)) = entries.last_mut() {
                if !last_val.is_empty() {
                    last_val.push_str(", ");
                }
                last_val.push_str(item.trim().trim_matches(['"', '\'']));
                continue;
            }
        }
        if (trimmed.starts_with(' ') || trimmed.starts_with('\t')) && !entries.is_empty() {
            if let Some((_, last_val)) = entries.last_mut() {
                if !last_val.is_empty() {
                    last_val.push(' ');
                }
                last_val.push_str(clean);
                continue;
            }
        }
        if let Some((k, v)) = clean.split_once(':') {
            entries.push((k.trim().to_owned(), v.trim().trim_matches('"').to_owned()));
        } else {
            return (None, text, 0);
        }
    }
    (None, text, 0)
}

fn strip_unescaped_trailing_pipe(s: &str) -> &str {
    let Some(before) = s.strip_suffix('|') else {
        return s;
    };
    let trailing_bs = before.bytes().rev().take_while(|&b| b == b'\\').count();
    if trailing_bs % 2 == 1 {
        s
    } else {
        before
    }
}

pub(crate) fn split_table_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = strip_unescaped_trailing_pipe(inner);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let bytes = inner.as_bytes();
    let mut i = 0;
    let mut code_ticks = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let run = i - start;
            if code_ticks == 0 {
                code_ticks = run;
            } else if code_ticks == run {
                code_ticks = 0;
            }
            cur.push_str(&inner[start..i]);
        } else if code_ticks == 0
            && bytes[i] == b'\\'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'|'
        {
            cur.push('|');
            i += 2;
        } else if code_ticks == 0 && bytes[i] == b'|' {
            cells.push(cur.trim().to_owned());
            cur.clear();
            i += 1;
        } else {
            let ch = inner[i..].chars().next().unwrap_or(' ');
            cur.push(ch);
            i += ch.len_utf8();
        }
    }
    cells.push(cur.trim().to_owned());
    cells
}

pub(crate) fn parse_table_delimiter(line: &str) -> Option<Vec<Align>> {
    if !line.contains('|') {
        return None;
    }
    let cells = split_table_cells(line);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in &cells {
        let t = cell.trim();
        if t.is_empty() {
            return None;
        }
        let left = t.starts_with(':');
        let right = t.ends_with(':');
        let core = t.trim_matches(':');
        if core.is_empty() || !core.bytes().all(|b| b == b'-') {
            return None;
        }
        aligns.push(match (left, right) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        });
    }
    Some(aligns)
}

pub(crate) fn maybe_convert_alert(
    mut q_blocks: Vec<DocBlock>,
    depth: u8,
    source_line: usize,
) -> DocBlock {
    if depth == 1 {
        if let Some(DocBlock::Paragraph { spans, .. }) = q_blocks.first_mut() {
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

pub(crate) fn unescape_url(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 1 < bytes.len()
            && matches!(
                bytes[i + 1],
                b'!'..=b'/' | b':'..=b'@' | b'['..=b'`' | b'{'..=b'~'
            )
        {
            out.push(bytes[i + 1] as char);
            i += 2;
        } else if bytes[i] == b'&' {
            if let Some((dec, next)) = try_html_entity(raw, i) {
                out.push_str(&dec);
                i = next;
                continue;
            }
            out.push('&');
            i += 1;
        } else {
            let ch = raw[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub(crate) fn try_autolink(input: &str, start: usize) -> Option<(String, String, usize)> {
    let rest = &input[start + 1..];
    let cap = rest.len().min(2048);
    let end = rest.as_bytes()[..cap].iter().position(|&b| b == b'>')?;
    let inner = &rest[..end];
    if inner.is_empty() || inner.bytes().any(|b| b.is_ascii_whitespace() || b == b'<') {
        return None;
    }
    if let Some(colon) = inner.find(':') {
        let scheme = &inner[..colon];
        if scheme.len() >= 2
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
        {
            return Some((inner.to_owned(), inner.to_owned(), start + 1 + end + 1));
        }
    }
    if inner.contains('@') && inner.contains('.') && !inner.starts_with('@') {
        let mut mailto = String::with_capacity(7 + inner.len());
        mailto.push_str("mailto:");
        mailto.push_str(inner);
        return Some((inner.to_owned(), mailto, start + 1 + end + 1));
    }
    None
}

pub(crate) fn try_html_entity(input: &str, start: usize) -> Option<(String, usize)> {
    let rest = &input[start + 1..];
    let cap = rest.len().min(13);
    let semi = rest.as_bytes()[..cap].iter().position(|&b| b == b';')?;
    if semi == 0 || semi > 12 {
        return None;
    }
    let name = &rest[..semi];
    let next = start + 1 + semi + 1;
    if let Some(num_str) = name.strip_prefix('#') {
        let code = if let Some(hex) = num_str
            .strip_prefix('x')
            .or_else(|| num_str.strip_prefix('X'))
        {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            num_str.parse::<u32>().ok()?
        };
        let ch = if code == 0 {
            '\u{FFFD}'
        } else {
            char::from_u32(code).unwrap_or('\u{FFFD}')
        };
        return Some((ch.to_string(), next));
    }
    let decoded = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "colon" => ":",
        "nbsp" => "\u{00A0}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "copy" => "\u{00A9}",
        "reg" => "\u{00AE}",
        "trade" => "\u{2122}",
        "hellip" => "\u{2026}",
        "bull" => "\u{2022}",
        "rarr" => "\u{2192}",
        "larr" => "\u{2190}",
        _ => return None,
    };
    Some((decoded.to_owned(), next))
}

fn is_valid_footnote_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Parses an inline GFM footnote reference `[^id]` (not followed by `(` which starts a normal link).
/// Top-level `[^id]: body` definitions are already extracted by `extract_footnotes` before inline parsing,
/// so an inline `[^id]:` followed by a colon (e.g. `Key findings[^1]:`) is a valid footnote reference.
pub(crate) fn try_footnote_ref(input: &str, start: usize) -> Option<(&str, usize)> {
    let rest = input.get(start..)?.strip_prefix("[^")?;
    let cap = rest.len().min(33);
    let close = rest.as_bytes()[..cap].iter().position(|&b| b == b']')?;
    let id = &rest[..close];
    if !is_valid_footnote_id(id) {
        return None;
    }
    let next = start + 2 + close + 1;
    let trailing = input.as_bytes().get(next).copied();
    if trailing == Some(b'(') {
        return None;
    }
    Some((id, next))
}

/// Extracts top-level `[^id]: body` GFM footnote definitions outside fenced code blocks,
/// returning `(content_lines, footnotes)` where each footnote carries `(id, body, line_1based)`.
pub(crate) fn extract_footnotes<'a>(
    lines: &[&'a str],
) -> (Vec<&'a str>, Vec<(String, String, usize)>) {
    let mut out_lines: Vec<&'a str> = Vec::with_capacity(lines.len());
    let mut notes: Vec<(String, String, usize)> = Vec::new();
    let mut in_fence: Option<(u8, usize)> = None;
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some((fc, flen)) = in_fence {
            if indent <= 3
                && trimmed.bytes().take_while(|&b| b == fc).count() >= flen
                && trimmed.trim_end().bytes().all(|b| b == fc)
            {
                in_fence = None;
            }
            out_lines.push(line);
            i += 1;
            continue;
        }
        if indent <= 3 {
            let first = trimmed.as_bytes().first().copied();
            if matches!(first, Some(b'`' | b'~')) {
                let fc = first.unwrap_or(b'`');
                let run = trimmed.bytes().take_while(|&b| b == fc).count();
                if run >= 3 && (fc == b'~' || !trimmed[run..].contains('`')) {
                    in_fence = Some((fc, run));
                    out_lines.push(line);
                    i += 1;
                    continue;
                }
            }
            if let Some(after) = trimmed.strip_prefix("[^") {
                if let Some(colon_idx) = after.find("]:") {
                    let id = &after[..colon_idx];
                    if is_valid_footnote_id(id) {
                        let start_line = i + 1;
                        let mut body = after[colon_idx + 2..].trim().to_owned();
                        i += 1;
                        while i < lines.len() {
                            let cont = lines[i];
                            if cont.starts_with("  ") || cont.starts_with('\t') {
                                if !body.is_empty() {
                                    body.push(' ');
                                }
                                body.push_str(cont.trim());
                                i += 1;
                            } else {
                                break;
                            }
                        }
                        notes.push((id.to_owned(), body, start_line));
                        continue;
                    }
                }
            }
        }
        out_lines.push(line);
        i += 1;
    }
    (out_lines, notes)
}

/// Appends a rendered Footnotes list section when GFM footnote definitions were collected.
pub(crate) fn append_footnote_blocks(
    footnotes: &[(String, String, usize)],
    defs: &[(String, String)],
    blocks: &mut Vec<DocBlock>,
) {
    if footnotes.is_empty() {
        return;
    }
    blocks.push(DocBlock::ThematicBreak);
    let mut items = Vec::with_capacity(footnotes.len());
    for (idx, (id, body, src_line)) in footnotes.iter().enumerate() {
        let mut spans = vec![DocSpan {
            text: format!("[{id}] "),
            style: SpanStyle {
                bold: true,
                ..SpanStyle::default()
            },
        }];
        crate::core::reader_md_inline::parse_inlines(body, defs, &SpanStyle::default(), &mut spans);
        items.push(crate::core::reader::ListItem {
            ordered: true,
            index: (idx + 1) as u64,
            task: None,
            depth: 0,
            source_line: *src_line,
            spans,
        });
    }
    blocks.push(DocBlock::List { items });
}

pub(crate) fn parse_inline_dest(input: &str, open_paren: usize) -> Option<(String, usize)> {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut pos = open_paren + 1;
    while pos < len && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if pos >= len {
        return None;
    }
    let url = if bytes[pos] == b'<' {
        let start = pos + 1;
        let mut end = start;
        while end < len && bytes[end] != b'>' && bytes[end] != b'\n' {
            end += 1;
        }
        if end >= len || bytes[end] != b'>' {
            return None;
        }
        pos = end + 1;
        input[start..end].to_owned()
    } else {
        let start = pos;
        let mut paren_depth = 0usize;
        while pos < len {
            match bytes[pos] {
                b'\\' if pos + 1 < len => pos += 2,
                b'(' => {
                    paren_depth += 1;
                    pos += 1;
                }
                b')' => {
                    if paren_depth == 0 {
                        break;
                    }
                    paren_depth -= 1;
                    pos += 1;
                }
                c if c.is_ascii_whitespace() => break,
                _ => pos += 1,
            }
        }
        unescape_url(&input[start..pos])
    };
    while pos < len && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if pos < len && (bytes[pos] == b'"' || bytes[pos] == b'\'') {
        let quote = bytes[pos];
        pos += 1;
        while pos < len && bytes[pos] != quote {
            if bytes[pos] == b'\\' && pos + 1 < len {
                pos += 2;
            } else {
                pos += 1;
            }
        }
        if pos >= len {
            return None;
        }
        pos += 1;
        while pos < len && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
    }
    if pos < len && bytes[pos] == b')' {
        Some((url, pos + 1))
    } else {
        None
    }
}
