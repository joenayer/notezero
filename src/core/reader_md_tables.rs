//! Markdown frontmatter, GFM Callout Alert, and GFM table helper parsers.

use crate::core::reader::{AlertKind, Align, DocBlock};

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
    let end = rest[..cap].find('>')?;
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
    let semi = rest[..cap].find(';')?;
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
