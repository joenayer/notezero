//! Multi-format auto-reader parsers for JSON/JSONL, RFC-4180 CSV/TSV, Log, Diff, and YAML/TOML.

use crate::core::reader::{
    spans_plain_text, Align, DiffLineKind, DocBlock, DocFormat, DocSpan, Document, OutlineEntry,
};
pub use crate::core::reader_structured::{
    is_secret_key, mask_secret_value, parse_env_config_doc, parse_xml_markup_doc,
};

/// Parses JSON or JSONL into a validated badge + pretty-printed structured code block.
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
        Ok(pretty) => Document {
            format: DocFormat::Json,
            blocks: vec![
                DocBlock::Badge {
                    label: "Valid JSON".to_owned(),
                    ok: true,
                    detail: format!("{} lines formatted", pretty.lines().count()),
                },
                DocBlock::CodeBlock {
                    lang: "json".to_owned(),
                    code: pretty,
                    source_line: 1,
                },
            ],
        },
        Err(first_err) => {
            // Try JSONL (newline-delimited JSON)
            let non_empty: Vec<&str> = trimmed
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            if non_empty.len() > 1 {
                let mut formatted = Vec::with_capacity(non_empty.len());
                let mut all_ok = true;
                for line in &non_empty {
                    if let Ok(p) = parse_and_format_json(line) {
                        formatted.push(p);
                    } else {
                        all_ok = false;
                        break;
                    }
                }
                if all_ok {
                    return Document {
                        format: DocFormat::Json,
                        blocks: vec![
                            DocBlock::Badge {
                                label: "Valid JSONL".to_owned(),
                                ok: true,
                                detail: format!("{} records", formatted.len()),
                            },
                            DocBlock::CodeBlock {
                                lang: "json".to_owned(),
                                code: formatted.join("\n"),
                                source_line: 1,
                            },
                        ],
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
    let records = parse_rfc4180(text, delimiter);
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
            if !trimmed.is_empty() && trimmed.replace([',', '$', '%'], "").parse::<f64>().is_err() {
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
    let delim_label = if delimiter == '\t' {
        "tab-delimited"
    } else {
        "comma-delimited"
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
        let upper = line.to_ascii_uppercase();
        let level = if upper.contains("FATAL") || upper.contains("CRITICAL") {
            fatal_count += 1;
            "FATAL"
        } else if upper.contains("ERROR") || upper.contains("[ERR]") {
            error_count += 1;
            "ERROR"
        } else if upper.contains("WARN") {
            warn_count += 1;
            "WARN"
        } else if upper.contains("INFO") {
            info_count += 1;
            "INFO"
        } else if upper.contains("DEBUG") || upper.contains("TRACE") {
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

    let mut parts: Vec<String> = Vec::new();
    if fatal_count > 0 {
        parts.push(format!("{fatal_count} FATAL"));
    }
    parts.push(format!("{error_count} ERROR"));
    parts.push(format!("{warn_count} WARN"));
    parts.push(format!("{info_count} INFO"));
    if debug_count > 0 {
        parts.push(format!("{debug_count} DEBUG"));
    }

    let mut blocks = Vec::with_capacity(log_blocks.len() + 1);
    blocks.push(DocBlock::Badge {
        label: DocFormat::Log.badge().to_owned(),
        ok: fatal_count == 0 && error_count == 0,
        detail: parts.join(" · "),
    });
    blocks.extend(log_blocks);

    Document {
        format: DocFormat::Log,
        blocks,
    }
}

/// Parses unified `.diff`/`.patch` files into structured `DocBlock::DiffLine` blocks.
pub fn parse_diff_doc(text: &str) -> Document {
    let mut blocks = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let kind = if line.starts_with("@@") {
            DiffLineKind::Hunk
        } else if line.starts_with("diff ")
            || line.starts_with("index ")
            || line.starts_with("+++ ")
            || line.starts_with("--- ")
        {
            DiffLineKind::Header
        } else if line.starts_with('+') {
            DiffLineKind::Added
        } else if line.starts_with('-') {
            DiffLineKind::Removed
        } else {
            DiffLineKind::Context
        };
        blocks.push(DocBlock::DiffLine {
            kind,
            text: line.to_owned(),
            source_line: idx + 1,
        });
    }
    Document {
        format: DocFormat::Diff,
        blocks,
    }
}

/// Parses YAML/TOML configuration files into structured key-value overview + code card.
pub fn parse_config_doc(text: &str, lang: &str, format: DocFormat) -> Document {
    let line_count = text.lines().count();
    Document {
        format,
        blocks: vec![
            DocBlock::Badge {
                label: format.badge().to_owned(),
                ok: true,
                detail: format!("{line_count} lines"),
            },
            DocBlock::CodeBlock {
                lang: lang.to_owned(),
                code: text.to_owned(),
                source_line: 1,
            },
        ],
    }
}

// --- Zero-dependency recursive-descent RFC 8259 JSON validator & pretty-printer ---

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, out: &mut String, indent: usize, depth: usize) -> Result<(), String> {
        if depth > 128 {
            return Err("JSON nesting depth exceeds 128".to_owned());
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(format!("Unexpected EOF at byte {}", self.pos));
        };
        match b {
            b'{' => self.parse_object(out, indent, depth + 1),
            b'[' => self.parse_array(out, indent, depth + 1),
            b'"' => self.parse_string(out),
            b't' => self.parse_literal(b"true", out),
            b'f' => self.parse_literal(b"false", out),
            b'n' => self.parse_literal(b"null", out),
            b'-' | b'0'..=b'9' => self.parse_number(out),
            _ => Err(format!(
                "Unexpected token '{}' at byte {}",
                b as char, self.pos
            )),
        }
    }

    fn parse_object(
        &mut self,
        out: &mut String,
        indent: usize,
        depth: usize,
    ) -> Result<(), String> {
        self.pos += 1; // '{'
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            out.push_str("{}");
            return Ok(());
        }
        out.push_str("{\n");
        let child_indent = indent + 2;
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("Expected object key string at byte {}", self.pos));
            }
            push_spaces(out, child_indent);
            self.parse_string(out)?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("Expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            out.push_str(": ");
            self.parse_value(out, child_indent, depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    out.push_str(",\n");
                }
                Some(b'}') => {
                    self.pos += 1;
                    out.push('\n');
                    push_spaces(out, indent);
                    out.push('}');
                    return Ok(());
                }
                _ => return Err(format!("Expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn parse_array(&mut self, out: &mut String, indent: usize, depth: usize) -> Result<(), String> {
        self.pos += 1; // '['
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            out.push_str("[]");
            return Ok(());
        }
        out.push_str("[\n");
        let child_indent = indent + 2;
        loop {
            self.skip_ws();
            push_spaces(out, child_indent);
            self.parse_value(out, child_indent, depth)?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                    out.push_str(",\n");
                }
                Some(b']') => {
                    self.pos += 1;
                    out.push('\n');
                    push_spaces(out, indent);
                    out.push(']');
                    return Ok(());
                }
                _ => return Err(format!("Expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn parse_string(&mut self, out: &mut String) -> Result<(), String> {
        let start = self.pos;
        self.pos += 1; // opening '"'
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                let s = std::str::from_utf8(&self.bytes[start..self.pos])
                    .map_err(|_| "Invalid UTF-8 in string".to_owned())?;
                out.push_str(s);
                return Ok(());
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err("Unterminated escape in JSON string".to_owned());
                };
                match esc {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => self.pos += 1,
                    b'u' => {
                        self.pos += 1;
                        if self.pos + 4 > self.bytes.len()
                            || !self.bytes[self.pos..self.pos + 4]
                                .iter()
                                .all(u8::is_ascii_hexdigit)
                        {
                            return Err(format!("Invalid \\u escape at byte {}", self.pos));
                        }
                        self.pos += 4;
                    }
                    _ => {
                        return Err(format!(
                            "Invalid escape '\\{}' at byte {}",
                            esc as char, self.pos
                        ))
                    }
                }
            } else if b < 0x20 {
                return Err(format!("Unescaped control character at byte {}", self.pos));
            } else {
                self.pos += 1;
            }
        }
        Err("Unterminated JSON string".to_owned())
    }

    fn parse_literal(&mut self, lit: &[u8], out: &mut String) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            if let Ok(s) = std::str::from_utf8(lit) {
                out.push_str(s);
            }
            Ok(())
        } else {
            Err(format!("Invalid literal at byte {}", self.pos))
        }
    }

    fn parse_number(&mut self, out: &mut String) -> Result<(), String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("Invalid number at byte {}", self.pos)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(format!("Expected digit after decimal at byte {}", self.pos));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(format!("Expected exponent digit at byte {}", self.pos));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if let Ok(s) = std::str::from_utf8(&self.bytes[start..self.pos]) {
            out.push_str(s);
        }
        Ok(())
    }
}

fn push_spaces(out: &mut String, count: usize) {
    for _ in 0..count {
        out.push(' ');
    }
}

fn parse_and_format_json(input: &str) -> Result<String, String> {
    let mut parser = JsonParser::new(input);
    let mut out = String::with_capacity(input.len() + 64);
    parser.parse_value(&mut out, 0, 0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(format!("Trailing characters at byte {}", parser.pos));
    }
    Ok(out)
}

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
