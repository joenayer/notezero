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
            let mut last_minus_path: Option<String> = None;
            let mut saw_diff_git = false;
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
                        if let Some(rest) = text.strip_prefix("diff --git ") {
                            saw_diff_git = true;
                            let label = rest.split_whitespace().last().unwrap_or(rest);
                            let label = label.strip_prefix("b/").unwrap_or(label);
                            out.push(OutlineEntry {
                                level: 1,
                                title: label.to_owned(),
                                source_line: *source_line,
                            });
                        } else if let Some(rest) = text.strip_prefix("--- ") {
                            let clean = rest.trim().strip_prefix("a/").unwrap_or(rest.trim());
                            last_minus_path = Some(clean.to_owned());
                        } else if let Some(rest) = text.strip_prefix("+++ ") {
                            if !saw_diff_git {
                                let trimmed = rest.trim();
                                let label = if trimmed == "/dev/null" {
                                    last_minus_path
                                        .clone()
                                        .unwrap_or_else(|| "deleted".to_owned())
                                } else {
                                    trimmed.strip_prefix("b/").unwrap_or(trimmed).to_owned()
                                };
                                out.push(OutlineEntry {
                                    level: 1,
                                    title: label,
                                    source_line: *source_line,
                                });
                            }
                            saw_diff_git = false;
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
                if let DocBlock::CodeBlock {
                    code, source_line, ..
                } = block
                {
                    for (idx, line) in code.lines().enumerate() {
                        if out.len() >= MAX_STRUCTURED_OUTLINE {
                            break;
                        }
                        if let Some(rest) = line.strip_prefix("  \"") {
                            if let Some((key, _)) = rest.split_once("\":") {
                                out.push(OutlineEntry {
                                    level: 1,
                                    title: key.to_owned(),
                                    source_line: source_line + idx,
                                });
                            }
                        } else if let Some(rest) = line.strip_prefix("    \"") {
                            if let Some((key, val)) = rest.split_once("\":") {
                                let vt = val.trim_start();
                                if vt.starts_with('{') || vt.starts_with('[') {
                                    out.push(OutlineEntry {
                                        level: 2,
                                        title: key.to_owned(),
                                        source_line: source_line + idx,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
        DocFormat::Toml => {
            let mut in_ml_double = false;
            let mut in_ml_single = false;
            for block in &doc.blocks {
                if let DocBlock::CodeBlock {
                    code, source_line, ..
                } = block
                {
                    let lines: Vec<&str> = code.lines().collect();
                    for (idx, line) in lines.iter().enumerate() {
                        if out.len() >= MAX_STRUCTURED_OUTLINE {
                            break;
                        }
                        let trimmed = line.trim();
                        if in_ml_double {
                            if trimmed.contains("\"\"\"") {
                                in_ml_double = false;
                            }
                            continue;
                        }
                        if in_ml_single {
                            if trimmed.contains("'''") {
                                in_ml_single = false;
                            }
                            continue;
                        }
                        if trimmed.matches("\"\"\"").count() % 2 == 1 {
                            in_ml_double = true;
                            continue;
                        }
                        if trimmed.matches("'''").count() % 2 == 1 {
                            in_ml_single = true;
                            continue;
                        }
                        let no_comment = trimmed
                            .split_once(" #")
                            .map_or(trimmed, |(left, _)| left.trim_end());
                        if no_comment.starts_with('[') && no_comment.ends_with(']') {
                            let is_array =
                                no_comment.starts_with("[[") && no_comment.ends_with("]]");
                            let inner = no_comment.trim_matches(['[', ']']).trim();
                            if !inner.is_empty() {
                                let level = if is_array || inner.contains('.') {
                                    2
                                } else {
                                    1
                                };
                                let mut title = inner.to_owned();
                                if is_array {
                                    for peek in lines.iter().skip(idx + 1).take(6) {
                                        let pt = peek.trim();
                                        if pt.starts_with('[') {
                                            break;
                                        }
                                        if let Some(rest) = pt
                                            .strip_prefix("name")
                                            .or_else(|| pt.strip_prefix("id"))
                                        {
                                            if let Some((_, val)) = rest.split_once('=') {
                                                let v = val.trim().trim_matches(['"', '\'']);
                                                if !v.is_empty() {
                                                    title = format!("{inner} ({v})");
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                                out.push(OutlineEntry {
                                    level,
                                    title,
                                    source_line: source_line + idx,
                                });
                            }
                        }
                    }
                }
            }
        }
        DocFormat::Yaml => {
            for block in &doc.blocks {
                if let DocBlock::CodeBlock {
                    code, source_line, ..
                } = block
                {
                    for (idx, line) in code.lines().enumerate() {
                        if out.len() >= MAX_STRUCTURED_OUTLINE {
                            break;
                        }
                        if line.starts_with('\t') {
                            continue;
                        }
                        let indent = line.bytes().take_while(|&b| b == b' ').count();
                        if indent != 0 && indent != 2 {
                            continue;
                        }
                        let trimmed = line.trim();
                        if trimmed.is_empty()
                            || trimmed.starts_with('#')
                            || trimmed.starts_with("- ")
                            || trimmed == "---"
                            || trimmed == "..."
                        {
                            continue;
                        }
                        if let Some((key, after)) = trimmed.split_once(':') {
                            let valid_l1 = indent == 0
                                && (after.is_empty()
                                    || after.starts_with(' ')
                                    || after.starts_with('\t'));
                            let valid_l2 = indent == 2
                                && (after.trim().is_empty() || after.trim().starts_with('#'));
                            if valid_l1 || valid_l2 {
                                let k = key.trim().trim_matches(['"', '\'']);
                                if !k.is_empty() {
                                    out.push(OutlineEntry {
                                        level: if indent == 0 { 1 } else { 2 },
                                        title: k.to_owned(),
                                        source_line: source_line + idx,
                                    });
                                }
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
                    if (level == "ERROR" || level == "FATAL")
                        && !text.starts_with(' ')
                        && !text.starts_with('\t')
                    {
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
        DocFormat::PlainText => crate::core::code_outline::extract_code_outline(doc, out),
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
