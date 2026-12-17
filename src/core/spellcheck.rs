//! OS-native spellcheck tokenizer, per-filetype eligibility, and safe span replacement.
//!
//! Pure-Rust core (`0 unsafe`): extracts natural-language prose words while skipping
//! fenced/inline Markdown code, URLs, hex literals, and `snake_case`/`camelCase`
//! code identifiers so programmers get zero false-positive noise.

use std::path::Path;

/// A candidate prose word with exact UTF-8 byte offsets and 1-based line/column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordSpan {
    pub byte_start: usize,
    pub byte_end: usize,
    pub line: usize,
    pub col: usize,
    pub word: String,
}

/// A misspelled word reported by the OS spellchecker along with ranked suggestions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellIssue {
    pub byte_start: usize,
    pub byte_end: usize,
    pub line: usize,
    pub col: usize,
    pub word: String,
    pub suggestions: Vec<String>,
}

const PROSE_EXTS: &[&str] = &["txt", "md", "markdown", "mdown", "mkd", "rst", "tex", "org"];

/// Returns `true` when spellcheck should run automatically for `path`
/// (untitled buffers and prose/Markdown documents; code/JSON/log files opt out).
pub fn should_spellcheck_path(path: Option<&str>) -> bool {
    let Some(p) = path else {
        return true;
    };
    let Some(ext) = Path::new(p).extension().and_then(|e| e.to_str()) else {
        return true;
    };
    PROSE_EXTS
        .iter()
        .any(|allowed| ext.eq_ignore_ascii_case(allowed))
}

fn is_code_like_token(tok: &str) -> bool {
    if tok.len() < 2 || tok.contains('_') || tok.contains("://") {
        return true;
    }
    if tok.starts_with("0x") || tok.starts_with("0X") {
        return true;
    }
    if tok.chars().any(|c| c.is_ascii_digit()) {
        return true;
    }
    // Skip camelCase / PascalCase-with-inner-caps like `camelCaseIdent` or `HTMLParser`.
    let mut seen_lower = false;
    for (idx, ch) in tok.chars().enumerate() {
        if ch.is_lowercase() {
            seen_lower = true;
        } else if ch.is_uppercase() && idx > 0 && seen_lower {
            return true;
        }
    }
    // Skip ALL_CAPS acronyms (e.g., JSON, HTTP, WIN32).
    if tok.chars().all(|c| !c.is_lowercase()) {
        return true;
    }
    false
}

/// Extracts prose words from `text` while skipping Markdown fenced code blocks,
/// inline backtick spans, URLs, and code-like identifiers.
pub fn extract_prose_words(text: &str) -> Vec<WordSpan> {
    let mut out = Vec::new();
    let mut in_fence = false;
    let mut line_start = 0usize;

    for (line_idx, raw_line) in text.split('\n').enumerate() {
        let line_num = line_idx + 1;
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            line_start += raw_line.len() + 1;
            continue;
        }
        if !in_fence {
            extract_line_words(raw_line, line_start, line_num, &mut out);
        }
        line_start += raw_line.len() + 1;
    }
    out
}

fn extract_line_words(
    line: &str,
    line_byte_offset: usize,
    line_num: usize,
    out: &mut Vec<WordSpan>,
) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut in_inline_code = false;

    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            i += 1;
            continue;
        }
        if in_inline_code {
            i += 1;
            continue;
        }
        // Skip URLs until whitespace or closing punctuation.
        if line[i..].starts_with("http://") || line[i..].starts_with("https://") {
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b')' | b']' | b'>')
            {
                i += 1;
            }
            continue;
        }

        let Some(ch) = line[i..].chars().next() else {
            break;
        };
        if ch.is_alphabetic() || ch == '_' {
            let start = i;
            let mut end = i + ch.len_utf8();
            while end < line.len() {
                let Some(next_ch) = line[end..].chars().next() else {
                    break;
                };
                if next_ch.is_alphanumeric() || next_ch == '_' || next_ch == '\'' {
                    end += next_ch.len_utf8();
                } else {
                    break;
                }
            }
            let raw = &line[start..end];
            let trimmed = raw.trim_matches('\'');
            let trim_lead = raw.len() - raw.trim_start_matches('\'').len();
            if !trimmed.is_empty() && !is_code_like_token(trimmed) {
                let b_start = line_byte_offset + start + trim_lead;
                let b_end = b_start + trimmed.len();
                let col = line[..start + trim_lead].chars().count() + 1;
                out.push(WordSpan {
                    byte_start: b_start,
                    byte_end: b_end,
                    line: line_num,
                    col,
                    word: trimmed.to_owned(),
                });
            }
            i = end;
        } else {
            i += ch.len_utf8();
        }
    }
}

/// Replaces the exact UTF-8 byte range of `issue` in `text` with `replacement`.
/// Returns `text.to_owned()` unchanged if offsets are out of bounds or non-char-boundary.
pub fn apply_spell_correction(text: &str, issue: &SpellIssue, replacement: &str) -> String {
    if issue.byte_start > issue.byte_end
        || issue.byte_end > text.len()
        || !text.is_char_boundary(issue.byte_start)
        || !text.is_char_boundary(issue.byte_end)
    {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..issue.byte_start]);
    out.push_str(replacement);
    out.push_str(&text[issue.byte_end..]);
    out
}
