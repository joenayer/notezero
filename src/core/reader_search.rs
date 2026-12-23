//! In-Reader document search matcher across all rendered `DocBlock` variants.

use crate::core::reader::{spans_plain_text, DocBlock, Document};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderMatch {
    pub block_index: usize,
    pub byte_start: usize,
    pub byte_end: usize,
}

fn collect_block_text(block: &DocBlock, out: &mut String) {
    match block {
        DocBlock::Heading { spans, .. } | DocBlock::Paragraph { spans, .. } => {
            out.push_str(&spans_plain_text(spans));
        }
        DocBlock::CodeBlock { code, .. } => out.push_str(code),
        DocBlock::BlockQuote { blocks, .. } | DocBlock::Alert { blocks, .. } => {
            for b in blocks {
                if !out.is_empty() {
                    out.push('\n');
                }
                collect_block_text(b, out);
            }
        }
        DocBlock::List { items } => {
            for item in items {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&spans_plain_text(&item.spans));
            }
        }
        DocBlock::Table { headers, rows, .. } => {
            for cell in headers {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(&spans_plain_text(cell));
            }
            for row in rows {
                for cell in row {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(&spans_plain_text(cell));
                }
            }
        }
        DocBlock::Frontmatter { entries } => {
            for (k, v) in entries {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(k);
                out.push_str(": ");
                out.push_str(v);
            }
        }
        DocBlock::Badge { label, detail, .. } => {
            out.push_str(label);
            if !detail.is_empty() {
                out.push(' ');
                out.push_str(detail);
            }
        }
        DocBlock::LogLine { level, text, .. } => {
            out.push_str(level);
            out.push(' ');
            out.push_str(text);
        }
        DocBlock::DiffLine { text, .. } | DocBlock::MathBlock { fallback: text, .. } => {
            out.push_str(text);
        }
        DocBlock::ThematicBreak => {}
    }
}

/// Finds all matches for `query` across rendered blocks of `doc`.
pub fn find_in_document(doc: &Document, query: &str, case_sensitive: bool) -> Vec<ReaderMatch> {
    if query.is_empty() {
        return Vec::new();
    }
    let needle = if case_sensitive {
        query.to_owned()
    } else {
        query.chars().flat_map(char::to_lowercase).collect()
    };
    let needle_len = needle.len();
    if needle_len == 0 {
        return Vec::new();
    }

    let mut matches = Vec::new();
    let mut buf = String::new();

    for (block_index, block) in doc.blocks.iter().enumerate() {
        buf.clear();
        collect_block_text(block, &mut buf);
        if buf.is_empty() {
            continue;
        }
        if case_sensitive {
            let mut offset = 0usize;
            while let Some(rel) = buf[offset..].find(&needle) {
                let start = offset + rel;
                let end = start + needle_len;
                matches.push(ReaderMatch {
                    block_index,
                    byte_start: start,
                    byte_end: end,
                });
                offset = end;
            }
        } else {
            let hay: String = buf.chars().flat_map(char::to_lowercase).collect();
            let mut offset = 0usize;
            while let Some(rel) = hay[offset..].find(&needle) {
                let start = offset + rel;
                let end = start + needle_len;
                matches.push(ReaderMatch {
                    block_index,
                    byte_start: start,
                    byte_end: end,
                });
                offset = end;
            }
        }
    }

    matches
}
