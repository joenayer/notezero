//! Structured document outline extraction for non-Markdown formats
//! (JSON, YAML, TOML, Diff, Log, CSV/TSV, EnvConfig, and XmlMarkup).

use crate::core::reader::{
    spans_plain_text, DiffLineKind, DocBlock, DocFormat, Document, OutlineEntry,
};

const MAX_STRUCTURED_OUTLINE: usize = 120;

/// Extracts section/key anchors for structured non-Markdown formats (JSON, YAML, TOML,
/// Diff, and CSV/TSV) so the collapsible Document Outline sidebar works across formats.
pub(crate) fn extract_structured_outline(doc: &Document, out: &mut Vec<OutlineEntry>) {
    match doc.format {
        DocFormat::Diff => {
            for block in &doc.blocks {
                if out.len() >= MAX_STRUCTURED_OUTLINE {
                    break;
                }
                if let DocBlock::DiffLine {
                    kind,
                    text,
                    source_line,
                } = block
                {
                    if *kind == DiffLineKind::Header {
                        if let Some(rest) = text.strip_prefix("+++ b/") {
                            out.push(OutlineEntry {
                                level: 1,
                                title: rest.trim().to_owned(),
                                source_line: *source_line,
                            });
                        } else if let Some(rest) = text.strip_prefix("diff --git ") {
                            let label = rest.split_whitespace().last().unwrap_or(rest);
                            let label = label.strip_prefix("b/").unwrap_or(label);
                            out.push(OutlineEntry {
                                level: 1,
                                title: label.to_owned(),
                                source_line: *source_line,
                            });
                        }
                    } else if *kind == DiffLineKind::Hunk {
                        out.push(OutlineEntry {
                            level: 2,
                            title: text.trim().to_owned(),
                            source_line: *source_line,
                        });
                    }
                }
            }
        }
        DocFormat::Json => {
            for block in &doc.blocks {
                if let DocBlock::CodeBlock { code, .. } = block {
                    for (idx, line) in code.lines().enumerate() {
                        if out.len() >= MAX_STRUCTURED_OUTLINE {
                            break;
                        }
                        if let Some(rest) = line.strip_prefix("  \"") {
                            if let Some((key, _)) = rest.split_once("\":") {
                                out.push(OutlineEntry {
                                    level: 1,
                                    title: key.to_owned(),
                                    source_line: idx + 1,
                                });
                            }
                        }
                    }
                }
            }
        }
        DocFormat::Toml => {
            for block in &doc.blocks {
                if let DocBlock::CodeBlock { code, .. } = block {
                    for (idx, line) in code.lines().enumerate() {
                        if out.len() >= MAX_STRUCTURED_OUTLINE {
                            break;
                        }
                        let trimmed = line.trim();
                        if trimmed.starts_with('[') && trimmed.ends_with(']') {
                            let is_array = trimmed.starts_with("[[") && trimmed.ends_with("]]");
                            let inner = trimmed.trim_matches(['[', ']']).trim();
                            if !inner.is_empty() {
                                let level = if is_array || inner.contains('.') {
                                    2
                                } else {
                                    1
                                };
                                out.push(OutlineEntry {
                                    level,
                                    title: inner.to_owned(),
                                    source_line: idx + 1,
                                });
                            }
                        }
                    }
                }
            }
        }
        DocFormat::Yaml => {
            for block in &doc.blocks {
                if let DocBlock::CodeBlock { code, .. } = block {
                    for (idx, line) in code.lines().enumerate() {
                        if out.len() >= MAX_STRUCTURED_OUTLINE {
                            break;
                        }
                        if line.starts_with(' ') || line.starts_with('\t') || line.starts_with('#')
                        {
                            continue;
                        }
                        let trimmed = line.trim();
                        if trimmed.is_empty() || trimmed == "---" || trimmed == "..." {
                            continue;
                        }
                        if let Some((key, _)) = trimmed.split_once(':') {
                            let k = key.trim().trim_matches(['"', '\'']);
                            if !k.is_empty() {
                                out.push(OutlineEntry {
                                    level: 1,
                                    title: k.to_owned(),
                                    source_line: idx + 1,
                                });
                            }
                        }
                    }
                }
            }
        }
        DocFormat::Csv | DocFormat::Tsv => {
            for block in &doc.blocks {
                if let DocBlock::Table {
                    headers,
                    source_line,
                    ..
                } = block
                {
                    if !headers.is_empty() {
                        out.push(OutlineEntry {
                            level: 1,
                            title: format!("Columns ({})", headers.len()),
                            source_line: *source_line,
                        });
                    }
                }
            }
        }
        DocFormat::Log => {
            const MAX_LOG_ERROR_OUTLINE: usize = 30;
            for block in &doc.blocks {
                if out.len() >= MAX_LOG_ERROR_OUTLINE {
                    break;
                }
                if let DocBlock::LogLine {
                    level,
                    text,
                    source_line,
                } = block
                {
                    if level == "ERROR" || level == "FATAL" {
                        let cleaned = strip_log_outline_prefix(text);
                        let snippet: String = if cleaned.chars().count() > 72 {
                            let head: String = cleaned.chars().take(72).collect();
                            format!("{head}…")
                        } else {
                            cleaned.to_owned()
                        };
                        out.push(OutlineEntry {
                            level: if level == "FATAL" { 1 } else { 2 },
                            title: format!("L{source_line} [{level}] {snippet}"),
                            source_line: *source_line,
                        });
                    }
                }
            }
        }
        DocFormat::EnvConfig => {
            for block in &doc.blocks {
                if let DocBlock::Table {
                    rows, source_line, ..
                } = block
                {
                    for (row_idx, row) in rows.iter().enumerate() {
                        if out.len() >= MAX_STRUCTURED_OUTLINE {
                            break;
                        }
                        if let Some(first_cell) = row.first() {
                            let key = spans_plain_text(first_cell);
                            let trimmed = key.trim();
                            if !trimmed.is_empty() {
                                out.push(OutlineEntry {
                                    level: 2,
                                    title: trimmed.to_owned(),
                                    source_line: source_line + row_idx,
                                });
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// Strips a leading ISO timestamp (`YYYY-MM-DD HH:MM:SS(.mmm)?` or ISO-8601 `T...Z`/`±HH:MM`)
/// and redundant leading severity token so the Document Outline shows the actual error message.
fn strip_log_outline_prefix(line: &str) -> &str {
    let trimmed = line.trim();
    let mut s = trimmed;
    let bracketed = s.starts_with('[');
    let candidate = if bracketed { &s[1..] } else { s };
    let b = candidate.as_bytes();
    if b.len() >= 10
        && b[0..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[5..7].iter().all(u8::is_ascii_digit)
        && b[7] == b'-'
        && b[8..10].iter().all(u8::is_ascii_digit)
    {
        let mut idx = 10;
        if b.len() >= 19
            && matches!(b[10], b' ' | b'T' | b't')
            && b[11..13].iter().all(u8::is_ascii_digit)
            && b[13] == b':'
            && b[14..16].iter().all(u8::is_ascii_digit)
            && b[16] == b':'
            && b[17..19].iter().all(u8::is_ascii_digit)
        {
            idx = 19;
            if idx < b.len() && matches!(b[idx], b'.' | b',') {
                idx += 1;
                while idx < b.len() && b[idx].is_ascii_digit() {
                    idx += 1;
                }
            }
            if idx < b.len() && matches!(b[idx], b'Z' | b'z') {
                idx += 1;
            } else if idx + 5 <= b.len() && matches!(b[idx], b'+' | b'-') {
                let tz_end = if idx + 6 <= b.len() && b[idx + 3] == b':' {
                    idx + 6
                } else {
                    idx + 5
                };
                if b[idx + 1..tz_end]
                    .iter()
                    .all(|&c| c.is_ascii_digit() || c == b':')
                {
                    idx = tz_end;
                }
            }
        }
        if bracketed && idx < b.len() && b[idx] == b']' {
            idx += 1;
        }
        s = candidate[idx..].trim_start_matches([' ', '\t', '-', ':', '|']);
    }

    let upper = s.to_ascii_uppercase();
    for tok in [
        "[FATAL]",
        "[CRITICAL]",
        "[ERROR]",
        "[ERR]",
        "FATAL",
        "CRITICAL",
        "ERROR",
    ] {
        if upper.starts_with(tok) {
            let after = &s[tok.len()..];
            if after.is_empty() || after.starts_with([' ', '\t', ':', '-', '|']) {
                s = after.trim_start_matches([' ', '\t', ':', '-', '|']);
                break;
            }
        }
    }

    if s.is_empty() {
        trimmed
    } else {
        s
    }
}
