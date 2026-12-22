//! Pure-Rust code-editing assistance: auto-indent on Enter and bounded bracket matching (#97 Slice 2).
//! Zero `unsafe` code, zero external crates, O(1)-bounded scans so large files stay instant.

/// Maximum scan radius in bytes for bracket matching so multi-megabyte files never stall.
pub const MAX_BRACKET_SCAN_BYTES: usize = 64 * 1024;

/// Clamps `byte_idx` to the nearest valid UTF-8 character boundary at or before `byte_idx`.
#[inline]
pub fn clamp_char_boundary(text: &str, byte_idx: usize) -> usize {
    let mut pos = byte_idx.min(text.len());
    while pos > 0 && !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

/// Computes the leading whitespace to insert after a newline when Enter is pressed at `cursor_byte`.
///
/// Preserves the current line's leading spaces/tabs up to the cursor and adds one extra
/// indentation level when the trimmed prefix ends with an opener (`{`, `(`, `[`, or `:`).
pub fn compute_auto_indent(
    text: &str,
    cursor_byte: usize,
    use_tabs: bool,
    tab_width: usize,
) -> String {
    let pos = clamp_char_boundary(text, cursor_byte);
    let prefix = &text[..pos];
    let line_start = prefix.rfind('\n').map_or(0, |i| i + 1);
    let line_prefix = &prefix[line_start..];
    let indent_len = line_prefix
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let mut out = String::from(&line_prefix[..indent_len]);

    let trimmed = line_prefix.trim_end_matches([' ', '\t', '\r']);
    if let Some(last) = trimmed.chars().last() {
        if matches!(last, '{' | '(' | '[' | ':') {
            if use_tabs {
                out.push('\t');
            } else {
                let width = tab_width.clamp(1, 8);
                for _ in 0..width {
                    out.push(' ');
                }
            }
        }
    }
    out
}

/// Returns the matching pair for an opening or closing ASCII bracket, plus scan direction
/// (`true` = scan forward from opener, `false` = scan backward from closer).
#[inline]
fn bracket_info(b: u8) -> Option<(u8, bool)> {
    match b {
        b'(' => Some((b')', true)),
        b'[' => Some((b']', true)),
        b'{' => Some((b'}', true)),
        b')' => Some((b'(', false)),
        b']' => Some((b'[', false)),
        b'}' => Some((b'{', false)),
        _ => None,
    }
}

/// Finds the matching bracket byte offset for the bracket at `cursor_byte` (or immediately
/// before `cursor_byte` if `cursor_byte` is not on a bracket).
///
/// Returns `Some((anchor_byte, match_byte))`. Skips brackets inside same-line single- or
/// double-quoted strings and caps the scan to `MAX_BRACKET_SCAN_BYTES` in either direction.
pub fn find_matching_bracket(text: &str, cursor_byte: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let pos = clamp_char_boundary(text, cursor_byte);
    let anchor = if pos < bytes.len() && bracket_info(bytes[pos]).is_some() {
        pos
    } else if pos > 0 && bracket_info(bytes[pos - 1]).is_some() {
        pos - 1
    } else {
        return None;
    };

    let open_or_close = bytes[anchor];
    let (target, forward) = bracket_info(open_or_close)?;
    if forward {
        scan_forward(bytes, anchor, open_or_close, target).map(|m| (anchor, m))
    } else {
        scan_backward(bytes, anchor, open_or_close, target).map(|m| (anchor, m))
    }
}

/// Computes a per-byte mask for a single line where `true` means active code (not inside a
/// `"..."` string literal, a single-quoted char literal like `'('`/`'\''`/`'\u{...}'`, or a
/// `//` line comment). Leaves Rust lifetimes (`'a`) and apostrophes (`don't`) as active code.
fn build_line_code_mask(line: &[u8]) -> Vec<bool> {
    let mut mask = vec![true; line.len()];
    let mut i = 0usize;
    while i < line.len() {
        let b = line[i];
        if b == b'/' && i + 1 < line.len() && line[i + 1] == b'/' {
            for slot in &mut mask[i..] {
                *slot = false;
            }
            break;
        }
        if b == b'"' {
            mask[i] = false;
            i += 1;
            while i < line.len() {
                mask[i] = false;
                if line[i] == b'\\' && i + 1 < line.len() {
                    mask[i + 1] = false;
                    i += 2;
                    continue;
                }
                if line[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'\'' {
            if let Some(end_idx) = char_literal_end(line, i) {
                for slot in &mut mask[i..=end_idx] {
                    *slot = false;
                }
                i = end_idx + 1;
                continue;
            }
        }
        i += 1;
    }
    mask
}

/// If `line[start]` (`'`) begins a single-quoted char literal (`'x'`, `'\n'`, `'\x7f'`,
/// `'\u{1F600}'`), returns the index of its closing `'`. Returns `None` for lifetimes (`'a`)
/// and apostrophes (`don't`).
fn char_literal_end(line: &[u8], start: usize) -> Option<usize> {
    if start > 0 && (line[start - 1].is_ascii_alphanumeric() || line[start - 1] == b'_') {
        return None;
    }
    let next = start + 1;
    if next >= line.len() {
        return None;
    }
    if line[next] == b'\\' {
        // Escaped char literal: '\n', '\'', '\xHH', '\u{...}' (cap scan to 12 bytes)
        let mut j = next + 2;
        let cap = (start + 14).min(line.len());
        while j < cap {
            if line[j] == b'\'' {
                return Some(j);
            }
            j += 1;
        }
        return None;
    }
    // Single UTF-8 scalar char followed immediately by '\''
    let first = line[next];
    let char_len = if first < 0x80 {
        1
    } else if (first & 0xE0) == 0xC0 {
        2
    } else if (first & 0xF0) == 0xE0 {
        3
    } else if (first & 0xF8) == 0xF0 {
        4
    } else {
        return None;
    };
    let close = next + char_len;
    if close < line.len() && line[close] == b'\'' {
        Some(close)
    } else {
        None
    }
}

fn line_bounds(bytes: &[u8], idx: usize) -> (usize, usize) {
    let mut s = idx;
    while s > 0 && bytes[s - 1] != b'\n' {
        s -= 1;
    }
    let mut e = idx;
    while e < bytes.len() && bytes[e] != b'\n' {
        e += 1;
    }
    (s, e)
}

fn scan_forward(bytes: &[u8], anchor: usize, open: u8, close: u8) -> Option<usize> {
    let end = (anchor + 1)
        .saturating_add(MAX_BRACKET_SCAN_BYTES)
        .min(bytes.len());
    let mut depth: usize = 1;
    let mut i = anchor + 1;
    let mut cur_line_start = usize::MAX;
    let mut cur_line_end = 0usize;
    let mut cur_mask: Vec<bool> = Vec::new();
    while i < end {
        let b = bytes[i];
        if b != open && b != close {
            i += 1;
            continue;
        }
        if i < cur_line_start || i >= cur_line_end {
            let (s, e) = line_bounds(bytes, i);
            cur_line_start = s;
            cur_line_end = e;
            cur_mask = build_line_code_mask(&bytes[s..e]);
        }
        if !cur_mask.get(i - cur_line_start).copied().unwrap_or(true) {
            i += 1;
            continue;
        }
        if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn scan_backward(bytes: &[u8], anchor: usize, close: u8, open: u8) -> Option<usize> {
    let limit = anchor.saturating_sub(MAX_BRACKET_SCAN_BYTES);
    let mut depth: usize = 1;
    let mut i = anchor;
    let mut cur_line_start = usize::MAX;
    let mut cur_line_end = 0usize;
    let mut cur_mask: Vec<bool> = Vec::new();
    while i > limit {
        i -= 1;
        let b = bytes[i];
        if b != open && b != close {
            continue;
        }
        if i < cur_line_start || i >= cur_line_end {
            let (s, e) = line_bounds(bytes, i);
            cur_line_start = s;
            cur_line_end = e;
            cur_mask = build_line_code_mask(&bytes[s..e]);
        }
        if !cur_mask.get(i - cur_line_start).copied().unwrap_or(true) {
            continue;
        }
        if b == close {
            depth += 1;
        } else if b == open {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Converts a UTF-8 byte offset in LF-normalized `text` into a 1-char-per-newline UTF-16 offset
/// (matching Win32 `RICHEDIT50W` internal `\r` line-break offsets).
pub fn utf8_lf_to_utf16_single_nl(text: &str, byte_pos: usize) -> usize {
    let pos = clamp_char_boundary(text, byte_pos);
    let mut u16_off = 0usize;
    for ch in text[..pos].chars() {
        u16_off += ch.len_utf16();
    }
    u16_off
}

/// Converts a UTF-8 byte offset into a Unicode scalar (`char`) offset for GTK `GtkTextIter`.
pub fn utf8_byte_to_char_offset(text: &str, byte_pos: usize) -> usize {
    let pos = clamp_char_boundary(text, byte_pos);
    text[..pos].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_auto_indent_preserves_and_indents_after_openers() {
        assert_eq!(compute_auto_indent("    let x = 1;", 14, false, 4), "    ");
        assert_eq!(compute_auto_indent("\t\tfoo();", 8, true, 4), "\t\t");
        assert_eq!(
            compute_auto_indent("    fn main() {", 15, false, 4),
            "        "
        );
        assert_eq!(compute_auto_indent("\tdef run():   ", 14, true, 4), "\t\t");
        assert_eq!(compute_auto_indent("  items = [", 11, false, 2), "    ");
        assert_eq!(compute_auto_indent("plain line", 10, false, 4), "");
        // Mid-line Enter only inspects text before the cursor.
        assert_eq!(compute_auto_indent("  foo { bar }", 5, false, 4), "  ");
        assert_eq!(compute_auto_indent("  foo { bar }", 7, false, 4), "      ");
    }

    #[test]
    fn issue_97_bracket_matching_nested_quotes_and_bounds() {
        let src = "fn f(a: [i32; 2]) { let s = \")}\"; return (a[0]); }";
        // Forward from '(' at index 4 -> ')' at index 16
        assert_eq!(find_matching_bracket(src, 4), Some((4, 16)));
        // Backward from cursor right after ')' at index 17 -> anchor 16, match 4
        assert_eq!(find_matching_bracket(src, 17), Some((16, 4)));
        // Outer '{' at 18 skips quoted ")}" and matches final '}' at src.len() - 1
        assert_eq!(find_matching_bracket(src, 18), Some((18, src.len() - 1)));
        assert_eq!(
            find_matching_bracket(src, src.len()),
            Some((src.len() - 1, 18))
        );
        // Unmatched opener returns None
        assert_eq!(find_matching_bracket("fn broken( {", 9), None);
        // Oversized distance beyond MAX_BRACKET_SCAN_BYTES returns None
        let huge = format!("({} )", "a".repeat(MAX_BRACKET_SCAN_BYTES + 16));
        assert_eq!(find_matching_bracket(&huge, 0), None);
    }

    #[test]
    fn issue_97_utf16_and_char_offset_conversions() {
        let s = "a\né😀b";
        // 'a'(1) + '\n'(1) + 'é'(1) + '😀'(2 u16, 1 char) = 5 u16, 4 chars before 'b'
        let b_idx = s.rfind('b').unwrap_or(0);
        assert_eq!(utf8_lf_to_utf16_single_nl(s, b_idx), 5);
        assert_eq!(utf8_byte_to_char_offset(s, b_idx), 4);
    }

    #[test]
    fn issue_97_bracket_matching_lifetimes_comments_escapes_and_crlf_indent() {
        // Rust lifetimes must not trigger quote skipping
        let rust_sig = "fn f<'a>(x: &'a str) -> &'a str { x }";
        let lp = rust_sig.find('(').unwrap_or(0);
        let rp = rust_sig.find(')').unwrap_or(0);
        assert_eq!(find_matching_bracket(rust_sig, lp), Some((lp, rp)));
        assert_eq!(find_matching_bracket(rust_sig, rp + 1), Some((rp, lp)));

        // Apostrophes & brackets inside // comments are ignored
        let with_comment =
            "fn g() {\n    // don't call (foo)\n    let c = '(';\n    let s = \"\\\\\\\"\";\n}";
        let lb = with_comment.find('{').unwrap_or(0);
        let rb = with_comment.rfind('}').unwrap_or(0);
        assert_eq!(find_matching_bracket(with_comment, lb), Some((lb, rb)));
        assert_eq!(find_matching_bracket(with_comment, rb), Some((rb, lb)));

        // CRLF auto-indent preserves leading spaces and indents after '{'
        assert_eq!(compute_auto_indent("  if ok {\r", 10, false, 4), "      ");

        // Single-line minified JSON backward scan stays linear and accurate
        let mut mini = String::from("[");
        for _ in 0..2000 {
            mini.push_str("{\"k\":1},");
        }
        mini.push(']');
        assert_eq!(
            find_matching_bracket(&mini, mini.len() - 1),
            Some((mini.len() - 1, 0))
        );
    }
}
