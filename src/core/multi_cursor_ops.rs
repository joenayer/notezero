//! Auxiliary pure-Rust helpers for multi-cursor byte/word mapping and bounded MCP column edits.

use crate::core::multi_cursor::{
    char_to_byte, split_lines_keep_empty, Caret, ColumnRect, MultiCursorState,
    MAX_COLUMN_RECT_LINES,
};

/// Upper bound on carets created by `select_all_occurrences` to prevent OOM on huge buffers.
pub const MAX_MULTI_CARETS: usize = 10_000;

/// Single-line half-open char-column selection span `[start_col, end_col)` on `line`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct CaretSpan {
    pub line: usize,
    pub start_col: usize,
    pub end_col: usize,
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Returns the identifier/word slice under (or immediately left of) `caret`, if any.
pub fn word_at_caret(text: &str, caret: Caret) -> Option<&str> {
    let line = text
        .split('\n')
        .nth(caret.line)
        .map(|l| l.trim_end_matches('\r'))?;
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    if chars.is_empty() {
        return None;
    }
    let anchor = if caret.col < chars.len() && is_word_char(chars[caret.col].1) {
        caret.col
    } else if caret.col > 0 && caret.col <= chars.len() && is_word_char(chars[caret.col - 1].1) {
        caret.col - 1
    } else {
        return None;
    };
    let mut start = anchor;
    while start > 0 && is_word_char(chars[start - 1].1) {
        start -= 1;
    }
    let mut end = anchor + 1;
    while end < chars.len() && is_word_char(chars[end].1) {
        end += 1;
    }
    let start_b = chars[start].0;
    let end_b = if end < chars.len() {
        chars[end].0
    } else {
        line.len()
    };
    (start_b < end_b).then_some(&line[start_b..end_b])
}

/// Finds all non-overlapping occurrences of `query` in `text` in a single `O(N)` pass and
/// returns carets at the end of each match plus per-caret selection spans for single-line queries
/// (capped at `MAX_MULTI_CARETS`, deduped). Multi-line queries return empty spans to avoid
/// cross-line span corruption.
pub(crate) fn find_all_occurrence_spans(text: &str, query: &str) -> (Vec<Caret>, Vec<CaretSpan>) {
    if query.is_empty() || text.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let single_line = !query.contains('\n') && !query.contains('\r');
    let query_chars = if single_line {
        query.chars().count()
    } else {
        0
    };
    let mut found = Vec::new();
    let mut spans = Vec::new();
    let mut line = 0usize;
    let mut line_start = 0usize;
    let mut last_byte = 0usize;
    let mut pos = 0usize;
    while pos < text.len() && found.len() < MAX_MULTI_CARETS {
        let Some(rel) = text[pos..].find(query) else {
            break;
        };
        let end_byte = pos + rel + query.len();
        let seg = &text[last_byte..end_byte];
        let nl_count = seg.bytes().filter(|&b| b == b'\n').count();
        if nl_count > 0 {
            line = line.saturating_add(nl_count);
            line_start = last_byte + seg.rfind('\n').map_or(0, |p| p + 1);
        }
        let col = text[line_start..end_byte]
            .trim_end_matches('\r')
            .chars()
            .count();
        found.push(Caret { line, col });
        if single_line && query_chars > 0 {
            let start_col = col.saturating_sub(query_chars);
            if start_col < col {
                spans.push(CaretSpan {
                    line,
                    start_col,
                    end_col: col,
                });
            }
        }
        last_byte = end_byte;
        pos = end_byte;
    }
    found.dedup();
    spans.dedup();
    (found, spans)
}

/// Replaces all non-overlapping single-line `spans` simultaneously with `replacement` in reverse
/// order, returning the updated LF-normalized text and the collapsed carets at each replacement's
/// end (with same-line offsets shifted accurately).
pub(crate) fn replace_caret_spans(
    text: &str,
    spans: &[CaretSpan],
    replacement: &str,
) -> (String, Vec<Caret>) {
    let mut sorted: Vec<CaretSpan> = spans
        .iter()
        .copied()
        .filter(|s| s.start_col < s.end_col)
        .collect();
    if sorted.is_empty() {
        return (text.to_owned(), Vec::new());
    }
    crate::core::compact_sort_by(&mut sorted, |a, b| a.cmp(b));
    let mut clean: Vec<CaretSpan> = Vec::with_capacity(sorted.len());
    for sp in sorted {
        if let Some(prev) = clean.last() {
            if prev.line == sp.line && sp.start_col < prev.end_col {
                continue;
            }
        }
        clean.push(sp);
    }
    let mut lines: Vec<String> = split_lines_keep_empty(text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let norm_rep = if replacement.contains('\r') {
        std::borrow::Cow::Owned(replacement.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(replacement)
    };
    let rep_newlines = norm_rep.bytes().filter(|&b| b == b'\n').count();
    let inserted_chars = norm_rep.chars().count();
    let last_line_chars = norm_rep
        .rsplit('\n')
        .next()
        .map_or(0, |tail| tail.chars().count());
    let mut carets = vec![Caret::default(); clean.len()];
    let mut edited = vec![false; clean.len()];
    for idx in (0..clean.len()).rev() {
        let sp = clean[idx];
        if let Some(line_str) = lines.get_mut(sp.line) {
            let len_chars = line_str.chars().count();
            let s = sp.start_col.min(len_chars);
            let e = sp.end_col.min(len_chars).max(s);
            let sb = char_to_byte(line_str, s);
            let eb = char_to_byte(line_str, e);
            line_str.replace_range(sb..eb, &norm_rep);
            edited[idx] = true;
            let removed = e - s;
            if rep_newlines == 0 {
                carets[idx] = Caret {
                    line: sp.line,
                    col: s.saturating_add(inserted_chars),
                };
                for later in &mut carets[(idx + 1)..] {
                    if later.line == sp.line {
                        later.col = later
                            .col
                            .saturating_add(inserted_chars)
                            .saturating_sub(removed);
                    } else {
                        break;
                    }
                }
            } else {
                carets[idx] = Caret {
                    line: sp.line,
                    col: last_line_chars,
                };
            }
        } else {
            carets[idx] = Caret {
                line: sp.line,
                col: sp.start_col,
            };
        }
    }
    if rep_newlines > 0 {
        let mut line_delta = 0usize;
        for idx in 0..carets.len() {
            if edited[idx] {
                line_delta = line_delta.saturating_add(rep_newlines);
            }
            carets[idx].line = carets[idx].line.saturating_add(line_delta);
        }
    }
    carets.dedup();
    (lines.join("\n"), carets)
}

pub(crate) fn replace_column_rect(text: &str, rect: ColumnRect, replacement: &str) -> String {
    let mut lines: Vec<String> = split_lines_keep_empty(text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let norm_rep = if replacement.contains('\r') {
        std::borrow::Cow::Owned(replacement.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(replacement)
    };
    for line_idx in rect.top_line..=rect.bottom_line {
        if let Some(line_str) = lines.get_mut(line_idx) {
            let len_chars = line_str.chars().count();
            let l_col = rect.left_col.min(len_chars);
            let r_col = rect.right_col.min(len_chars).max(l_col);
            let sb = char_to_byte(line_str, l_col);
            let eb = char_to_byte(line_str, r_col);
            line_str.replace_range(sb..eb, &norm_rep);
        }
    }
    lines.join("\n")
}

pub(crate) fn apply_insert_carets(text: &str, carets: &mut Vec<Caret>, insert: &str) -> String {
    if carets.is_empty() || insert.is_empty() {
        return text.to_owned();
    }
    let mut lines: Vec<String> = split_lines_keep_empty(text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let norm_ins = if insert.contains('\r') {
        std::borrow::Cow::Owned(insert.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(insert)
    };
    let ins_newlines = norm_ins.bytes().filter(|&b| b == b'\n').count();
    let insert_chars = norm_ins.chars().count();
    let last_line_chars = norm_ins
        .rsplit('\n')
        .next()
        .map_or(0, |tail| tail.chars().count());
    crate::core::compact_sort_by(carets, |a, b| a.cmp(b));
    carets.dedup();
    let mut updated = carets.clone();
    let mut edited = vec![false; updated.len()];
    for idx in (0..updated.len()).rev() {
        let c = updated[idx];
        if let Some(line_str) = lines.get_mut(c.line) {
            let char_len = line_str.chars().count();
            let col = c.col.min(char_len);
            let byte_idx = char_to_byte(line_str, col);
            line_str.insert_str(byte_idx, &norm_ins);
            edited[idx] = true;
            if ins_newlines == 0 {
                updated[idx] = Caret {
                    line: c.line,
                    col: col.saturating_add(insert_chars),
                };
                for later in &mut updated[(idx + 1)..] {
                    if later.line == c.line {
                        later.col = later.col.saturating_add(insert_chars);
                    } else {
                        break;
                    }
                }
            } else {
                updated[idx] = Caret {
                    line: c.line,
                    col: last_line_chars,
                };
            }
        }
    }
    if ins_newlines > 0 {
        let mut line_delta = 0usize;
        for idx in 0..updated.len() {
            if edited[idx] {
                line_delta = line_delta.saturating_add(ins_newlines);
            }
            updated[idx].line = updated[idx].line.saturating_add(line_delta);
        }
    }
    *carets = updated;
    lines.join("\n")
}

pub(crate) fn apply_backspace_carets(text: &str, carets: &mut Vec<Caret>) -> String {
    if carets.is_empty() {
        return text.to_owned();
    }
    let mut lines: Vec<String> = split_lines_keep_empty(text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    crate::core::compact_sort_by(carets, |a, b| a.cmp(b));
    carets.dedup();
    let mut updated = carets.clone();
    for idx in (0..updated.len()).rev() {
        let c = updated[idx];
        if let Some(line_str) = lines.get_mut(c.line) {
            let char_len = line_str.chars().count();
            let col = c.col.min(char_len);
            if col > 0 {
                let start_b = char_to_byte(line_str, col - 1);
                let end_b = char_to_byte(line_str, col);
                line_str.replace_range(start_b..end_b, "");
                updated[idx] = Caret {
                    line: c.line,
                    col: col - 1,
                };
                for later in &mut updated[(idx + 1)..] {
                    if later.line == c.line {
                        later.col = later.col.saturating_sub(1);
                    } else {
                        break;
                    }
                }
            }
        }
    }
    updated.dedup();
    *carets = updated;
    lines.join("\n")
}

pub(crate) fn apply_delete_carets(text: &str, carets: &mut Vec<Caret>) -> String {
    if carets.is_empty() {
        return text.to_owned();
    }
    let mut lines: Vec<String> = split_lines_keep_empty(text)
        .into_iter()
        .map(str::to_owned)
        .collect();
    crate::core::compact_sort_by(carets, |a, b| a.cmp(b));
    carets.dedup();
    for idx in (0..carets.len()).rev() {
        let c = carets[idx];
        if let Some(line_str) = lines.get_mut(c.line) {
            let char_len = line_str.chars().count();
            if c.col < char_len {
                let sb = char_to_byte(line_str, c.col);
                let eb = char_to_byte(line_str, c.col + 1);
                line_str.replace_range(sb..eb, "");
                for later in &mut carets[(idx + 1)..] {
                    if later.line == c.line {
                        later.col = later.col.saturating_sub(1);
                    } else {
                        break;
                    }
                }
            }
        }
    }
    carets.dedup();
    lines.join("\n")
}

/// Converts a 0-based `(line, char_col)` caret into a UTF-8 byte offset in `text`.
pub fn caret_to_byte_offset(text: &str, caret: Caret) -> usize {
    let mut byte_off = 0usize;
    for (idx, seg) in text.split('\n').enumerate() {
        let clean = seg.trim_end_matches('\r');
        if idx == caret.line {
            return byte_off + char_to_byte(clean, caret.col);
        }
        byte_off = byte_off.saturating_add(seg.len()).saturating_add(1);
    }
    text.len()
}

/// Converts a UTF-8 byte offset in `text` into a 0-based `(line, char_col)` caret.
pub fn byte_offset_to_caret(text: &str, byte_idx: usize) -> Caret {
    let mut clamped = byte_idx.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let prefix = &text[..clamped];
    let line = prefix.bytes().filter(|&b| b == b'\n').count();
    let line_start = prefix.rfind('\n').map_or(0, |p| p + 1);
    let col = prefix[line_start..].trim_end_matches('\r').chars().count();
    Caret { line, col }
}

/// Bounded column-edit entrypoint used by MCP `notezero_column_edit` to prevent unbounded
/// caret allocation or output expansion (#90).
pub fn run_column_edit_checked(
    text: &str,
    op: &str,
    rect: ColumnRect,
    value: &str,
    max_output_bytes: usize,
) -> Result<String, String> {
    let top = rect.top_line.min(rect.bottom_line);
    let bottom = rect.top_line.max(rect.bottom_line);
    let span = bottom.saturating_sub(top).saturating_add(1);
    if span > MAX_COLUMN_RECT_LINES {
        return Err(format!(
            "Column selection span ({span} lines) exceeds the {MAX_COLUMN_RECT_LINES}-line safety limit."
        ));
    }
    let line_count = split_lines_keep_empty(text).len();
    let affected = if top >= line_count {
        0
    } else {
        bottom.min(line_count - 1) - top + 1
    };
    if matches!(op, "insert" | "paste_block") {
        let single_row = !value.contains('\n');
        let added = if op == "insert" || single_row {
            affected.checked_mul(value.len())
        } else {
            Some(value.len())
        };
        let est = added.and_then(|add| text.len().checked_add(add));
        if est.is_none_or(|n| n > max_output_bytes) {
            return Err(format!(
                "Column edit output would exceed the {max_output_bytes}-byte safety limit."
            ));
        }
    }
    let mut mc = MultiCursorState::default();
    mc.set_column_rect(
        rect.top_line,
        rect.left_col,
        rect.bottom_line,
        rect.right_col,
    );
    let out = match op {
        "insert" => mc.apply_insert(text, value),
        "backspace" => mc.apply_backspace(text),
        "copy_block" => mc.copy_column_block(text),
        "paste_block" => mc.paste_column_block(text, value),
        other => {
            return Err(format!(
                "Unsupported column op '{other}'. Use insert, backspace, copy_block, or paste_block."
            ));
        }
    };
    if out.len() > max_output_bytes {
        return Err(format!(
            "Column edit output ({} bytes) exceeds the {max_output_bytes}-byte safety limit.",
            out.len()
        ));
    }
    Ok(out)
}
