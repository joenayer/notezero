//! Multi-format auto-reader parsers for JSON/JSONL, RFC-4180 CSV/TSV, Log, Diff, and YAML/TOML.

use crate::core::json_fmt::{parse_and_format_json, strip_jsonc};
use crate::core::reader::{Align, DiffLineKind, DocBlock, DocFormat, DocSpan, Document};
pub(crate) use crate::core::reader_outline::extract_structured_outline;
pub use crate::core::reader_structured::{
    is_secret_key, mask_secret_value, parse_env_config_doc, parse_xml_markup_doc,
};

fn push_chunked_code_blocks(blocks: &mut Vec<DocBlock>, lang: &str, code: String) {
    const CHUNK_LINES: usize = 200;
    let lines: Vec<&str> = code.lines().collect();
    if lines.len() <= CHUNK_LINES {
        blocks.push(DocBlock::CodeBlock {
            lang: lang.to_owned(),
            code,
            source_line: 1,
        });
        return;
    }
    for (chunk_idx, chunk) in lines.chunks(CHUNK_LINES).enumerate() {
        blocks.push(DocBlock::CodeBlock {
            lang: lang.to_owned(),
            code: chunk.join("\n"),
            source_line: chunk_idx * CHUNK_LINES + 1,
        });
    }
}

/// Parses JSON, JSONC (comments + trailing commas), or JSONL into a validated badge
/// + pretty-printed structured code block(s).
pub fn parse_json_doc(text: &str) -> Document {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Document {
            format: DocFormat::Json,
            blocks: vec![DocBlock::Badge {
                label: "JSON".to_owned(),
                ok: false,
                detail: "Empty document".to_owned(),
            }],
        };
    }

    match parse_and_format_json(trimmed) {
        Ok(pretty) => {
            let line_count = pretty.lines().count();
            let mut blocks = vec![DocBlock::Badge {
                label: "Valid JSON".to_owned(),
                ok: true,
                detail: format!("{line_count} lines formatted"),
            }];
            push_chunked_code_blocks(&mut blocks, "json", pretty);
            Document {
                format: DocFormat::Json,
                blocks,
            }
        }
        Err(first_err) => {
            // Try JSONC (comments / trailing commas) before JSONL fallback
            if trimmed.contains("//") || trimmed.contains("/*") || trimmed.contains(',') {
                let cleaned = strip_jsonc(trimmed);
                if cleaned != trimmed {
                    if let Ok(pretty) = parse_and_format_json(&cleaned) {
                        let line_count = pretty.lines().count();
                        let mut blocks = vec![DocBlock::Badge {
                            label: "JSONC".to_owned(),
                            ok: true,
                            detail: format!("{line_count} lines formatted"),
                        }];
                        push_chunked_code_blocks(&mut blocks, "json", pretty);
                        return Document {
                            format: DocFormat::Json,
                            blocks,
                        };
                    }
                }
            }

            // Tolerant JSONL (newline-delimited JSON)
            let non_empty: Vec<(usize, &str)> = trimmed
                .lines()
                .enumerate()
                .map(|(i, l)| (i + 1, l.trim()))
                .filter(|(_, l)| !l.is_empty())
                .collect();
            if non_empty.len() > 1 {
                let mut formatted = Vec::with_capacity(non_empty.len());
                let mut ok_count = 0usize;
                let mut err_count = 0usize;
                for (ln, line) in &non_empty {
                    if let Ok(p) = parse_and_format_json(line) {
                        ok_count += 1;
                        formatted.push(p);
                    } else {
                        err_count += 1;
                        formatted.push(format!("// Line {ln}: invalid JSON\n{line}"));
                    }
                }
                if ok_count >= 2 {
                    let detail = if err_count == 0 {
                        format!("{ok_count} records")
                    } else {
                        format!("{ok_count} records · {err_count} invalid")
                    };
                    let mut blocks = vec![DocBlock::Badge {
                        label: "Valid JSONL".to_owned(),
                        ok: err_count == 0,
                        detail,
                    }];
                    push_chunked_code_blocks(&mut blocks, "json", formatted.join("\n"));
                    return Document {
                        format: DocFormat::Json,
                        blocks,
                    };
                }
            }
            Document {
                format: DocFormat::Json,
                blocks: vec![
                    DocBlock::Badge {
                        label: "Invalid JSON".to_owned(),
                        ok: false,
                        detail: first_err,
                    },
                    DocBlock::CodeBlock {
                        lang: "json".to_owned(),
                        code: text.to_owned(),
                        source_line: 1,
                    },
                ],
            }
        }
    }
}

/// Parses RFC-4180 CSV or TSV into a structured, column-aligned `DocBlock::Table`.
pub fn parse_csv_doc(text: &str, delimiter: char) -> Document {
    let format = if delimiter == '\t' {
        DocFormat::Tsv
    } else {
        DocFormat::Csv
    };
    let clean_text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let effective_delim = if delimiter == ',' {
        let first_line = clean_text.lines().next().unwrap_or("");
        if !first_line.contains(',') && first_line.contains(';') {
            ';'
        } else {
            ','
        }
    } else {
        delimiter
    };
    let records = parse_rfc4180(clean_text, effective_delim);
    if records.is_empty() {
        return Document {
            format,
            blocks: vec![DocBlock::Badge {
                label: format.badge().to_owned(),
                ok: true,
                detail: "0 rows".to_owned(),
            }],
        };
    }

    let col_count = records.iter().map(Vec::len).max().unwrap_or(0);
    let mut header_row = records[0].clone();
    header_row.resize(col_count, String::new());
    let headers: Vec<Vec<DocSpan>> = header_row
        .into_iter()
        .map(|cell| vec![DocSpan::plain(cell)])
        .collect();

    let mut rows = Vec::with_capacity(records.len().saturating_sub(1));
    let mut col_numeric = vec![true; col_count];
    for rec in records.iter().skip(1) {
        let mut cells = Vec::with_capacity(col_count);
        for (c, is_num) in col_numeric.iter_mut().enumerate().take(col_count) {
            let val = rec.get(c).map_or("", String::as_str);
            let trimmed = val.trim();
            if !trimmed.is_empty() && !is_numeric_cell(trimmed) {
                *is_num = false;
            }
            cells.push(vec![DocSpan::plain(val)]);
        }
        rows.push(cells);
    }

    let alignments: Vec<Align> = col_numeric
        .into_iter()
        .map(|is_num| {
            if is_num && !rows.is_empty() {
                Align::Right
            } else {
                Align::Left
            }
        })
        .collect();

    let total_rows = rows.len();
    let delim_label = match effective_delim {
        '\t' => "tab-delimited",
        ';' => "semicolon-delimited",
        _ => "comma-delimited",
    };
    let mut blocks = vec![DocBlock::Badge {
        label: format.badge().to_owned(),
        ok: true,
        detail: format!("{total_rows} rows × {col_count} cols · {delim_label}"),
    }];

    const CSV_SECTION_SIZE: usize = 40;
    if total_rows > CSV_SECTION_SIZE {
        for (chunk_idx, chunk) in rows.chunks(CSV_SECTION_SIZE).enumerate() {
            let start_row = chunk_idx * CSV_SECTION_SIZE + 1;
            let end_row = start_row + chunk.len() - 1;
            let source_line = if chunk_idx == 0 { 1 } else { start_row + 1 };
            blocks.push(DocBlock::Heading {
                level: 2,
                source_line,
                spans: vec![DocSpan::plain(format!("Rows {start_row}–{end_row}"))],
            });
            blocks.push(DocBlock::Table {
                headers: headers.clone(),
                alignments: alignments.clone(),
                rows: chunk.to_vec(),
                source_line,
            });
        }
    } else {
        blocks.push(DocBlock::Table {
            headers,
            alignments,
            rows,
            source_line: 1,
        });
    }

    Document { format, blocks }
}

/// Parses RFC-4180 delimited records supporting quoted fields, embedded newlines, and `""` escapes.
pub fn parse_rfc4180(input: &str, delimiter: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            in_quotes = true;
        } else if ch == delimiter {
            row.push(std::mem::take(&mut field));
        } else if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            if !row.iter().all(String::is_empty) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else if ch == '\n' {
            row.push(std::mem::take(&mut field));
            if !row.iter().all(String::is_empty) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else {
            field.push(ch);
        }
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        if !row.iter().all(String::is_empty) {
            rows.push(row);
        }
    }
    rows
}

fn has_word_token(haystack: &str, token: &str) -> bool {
    let hb = haystack.as_bytes();
    let tb = token.as_bytes();
    if tb.is_empty() || tb.len() > hb.len() {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(token) {
        let pos = start + rel;
        let before_ok = pos == 0 || !(hb[pos - 1].is_ascii_alphanumeric() || hb[pos - 1] == b'_');
        let end = pos + tb.len();
        let after_ok = end == hb.len() || !(hb[end].is_ascii_alphanumeric() || hb[end] == b'_');
        if before_ok && after_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

/// Parses `.log` files into a top severity-summary `DocBlock::Badge` followed by
/// level-tagged `DocBlock::LogLine` blocks.
pub fn parse_log_doc(text: &str) -> Document {
    let mut log_blocks = Vec::new();
    let mut fatal_count: usize = 0;
    let mut error_count: usize = 0;
    let mut warn_count: usize = 0;
    let mut info_count: usize = 0;
    let mut debug_count: usize = 0;

    for (idx, line) in text.lines().enumerate() {
        let prefix: String = line
            .chars()
            .take(96)
            .collect::<String>()
            .to_ascii_uppercase();
        let level = if has_word_token(&prefix, "FATAL") || has_word_token(&prefix, "CRITICAL") {
            fatal_count += 1;
            "FATAL"
        } else if has_word_token(&prefix, "ERROR")
            || prefix.contains("[ERR]")
            || has_word_token(&prefix, "ERR")
        {
            error_count += 1;
            "ERROR"
        } else if has_word_token(&prefix, "WARN") || has_word_token(&prefix, "WARNING") {
            warn_count += 1;
            "WARN"
        } else if has_word_token(&prefix, "INFO") {
            info_count += 1;
            "INFO"
        } else if has_word_token(&prefix, "DEBUG") || has_word_token(&prefix, "TRACE") {
            debug_count += 1;
            "DEBUG"
        } else {
            "TEXT"
        };
        log_blocks.push(DocBlock::LogLine {
            level: level.to_owned(),
            text: line.to_owned(),
            source_line: idx + 1,
        });
    }

    let mut detail = String::with_capacity(64);
    let mut push_stat = |n: usize, label: &str| {
        if !detail.is_empty() {
            detail.push_str(" · ");
        }
        let _ = std::fmt::Write::write_fmt(&mut detail, format_args!("{n} {label}"));
    };
    if fatal_count > 0 {
        push_stat(fatal_count, "FATAL");
    }
    push_stat(error_count, "ERROR");
    push_stat(warn_count, "WARN");
    push_stat(info_count, "INFO");
    if debug_count > 0 {
        push_stat(debug_count, "DEBUG");
    }

    let mut blocks = Vec::with_capacity(log_blocks.len() + 1);
    blocks.push(DocBlock::Badge {
        label: DocFormat::Log.badge().to_owned(),
        ok: fatal_count == 0 && error_count == 0,
        detail,
    });
    blocks.extend(log_blocks);

    Document {
        format: DocFormat::Log,
        blocks,
    }
}

/// Parses unified `.diff`/`.patch` files into a summary `Badge` + `DocBlock::DiffLine` blocks.
pub fn parse_diff_doc(text: &str) -> Document {
    let mut line_blocks = Vec::new();
    let mut files: usize = 0;
    let mut adds: usize = 0;
    let mut dels: usize = 0;
    for (idx, line) in text.lines().enumerate() {
        let kind = if line.starts_with("@@") {
            DiffLineKind::Hunk
        } else if line.starts_with("diff ")
            || line.starts_with("index ")
            || line.starts_with("+++ ")
            || line.starts_with("--- ")
            || line.starts_with("new file mode ")
            || line.starts_with("deleted file mode ")
            || line.starts_with("rename ")
            || line.starts_with("Binary files ")
        {
            if line.starts_with("+++ ") {
                files += 1;
            }
            DiffLineKind::Header
        } else if line.starts_with('+') {
            adds += 1;
            DiffLineKind::Added
        } else if line.starts_with('-') {
            dels += 1;
            DiffLineKind::Removed
        } else {
            DiffLineKind::Context
        };
        line_blocks.push(DocBlock::DiffLine {
            kind,
            text: line.to_owned(),
            source_line: idx + 1,
        });
    }
    let file_word = if files == 1 { "file" } else { "files" };
    let mut blocks = Vec::with_capacity(line_blocks.len() + 1);
    blocks.push(DocBlock::Badge {
        label: DocFormat::Diff.badge().to_owned(),
        ok: true,
        detail: format!("{files} {file_word} · +{adds} -{dels}"),
    });
    blocks.extend(line_blocks);
    Document {
        format: DocFormat::Diff,
        blocks,
    }
}

/// Parses YAML/TOML configuration files into structured key-value overview + code card.
pub fn parse_config_doc(text: &str, lang: &str, format: DocFormat) -> Document {
    let line_count = text.lines().count();
    let tab_line = if format == DocFormat::Yaml {
        text.lines()
            .enumerate()
            .find(|(_, l)| l.starts_with('\t'))
            .map(|(i, _)| i + 1)
    } else {
        None
    };
    let (ok, detail) = match tab_line {
        Some(ln) => (
            false,
            format!("{line_count} lines · tab indent at line {ln}"),
        ),
        None => (true, format!("{line_count} lines")),
    };
    let mut blocks = vec![DocBlock::Badge {
        label: format.badge().to_owned(),
        ok,
        detail,
    }];
    push_chunked_code_blocks(&mut blocks, lang, text.to_owned());
    Document { format, blocks }
}

/// Returns true when a trimmed CSV cell represents a numeric/currency/percentage value
/// without pulling `core::num::dec2flt`'s 10 KiB float-parsing tables into the binary.
fn is_numeric_cell(s: &str) -> bool {
    let mut saw_digit = false;
    let mut saw_dot = false;
    let mut saw_exp = false;
    let mut expect_exp_digit = false;
    let mut prev_was_exp = false;
    let mut first = true;
    for b in s.bytes() {
        if matches!(b, b',' | b'$' | b'%') {
            continue;
        }
        if matches!(b, b'+' | b'-') && (first || prev_was_exp) {
            first = false;
            prev_was_exp = false;
            continue;
        }
        first = false;
        prev_was_exp = false;
        if b.is_ascii_digit() {
            saw_digit = true;
            expect_exp_digit = false;
        } else if b == b'.' && !saw_dot && !saw_exp {
            saw_dot = true;
        } else if matches!(b, b'e' | b'E') && saw_digit && !saw_exp {
            saw_exp = true;
            expect_exp_digit = true;
            prev_was_exp = true;
        } else {
            return false;
        }
    }
    saw_digit && !expect_exp_digit
}
