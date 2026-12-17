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

pub(crate) fn split_table_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let bytes = inner.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() && bytes[i + 1] == b'|' {
            cur.push('|');
            i += 2;
        } else if bytes[i] == b'|' {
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
    if !line.contains('|') && !line.contains('-') {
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
