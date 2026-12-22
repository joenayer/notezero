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

fn scan_forward(bytes: &[u8], anchor: usize, open: u8, close: u8) -> Option<usize> {
    let end = (anchor + 1)
        .saturating_add(MAX_BRACKET_SCAN_BYTES)
        .min(bytes.len());
    let mut depth: usize = 1;
    let mut quote: u8 = 0;
    let mut i = anchor + 1;
    while i < end {
        let b = bytes[i];
        if b == b'\n' {
            quote = 0;
            i += 1;
            continue;
        }
        if quote != 0 {
            if b == b'\\' && i + 1 < end && bytes[i + 1] != b'\n' {
                i += 2;
                continue;
            }
            if b == quote {
                quote = 0;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == open {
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

/// Checks whether byte index `idx` on its line is inside a `"..."` or `'...'` string literal.
fn is_quoted_on_line(bytes: &[u8], line_start: usize, idx: usize) -> bool {
    let mut quote: u8 = 0;
    let mut i = line_start;
    while i < idx {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' && i + 1 < idx {
                i += 2;
                continue;
            }
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        }
        i += 1;
    }
    quote != 0
}

fn scan_backward(bytes: &[u8], anchor: usize, close: u8, open: u8) -> Option<usize> {
    let limit = anchor.saturating_sub(MAX_BRACKET_SCAN_BYTES);
    let mut depth: usize = 1;
    let mut i = anchor;
    // Track current line start lazily only when encountering candidate brackets.
    let mut cached_line_end = usize::MAX;
    let mut cached_line_start = 0usize;
    while i > limit {
        i -= 1;
        let b = bytes[i];
        if b != open && b != close {
            continue;
        }
        if i < cached_line_start || i >= cached_line_end {
            cached_line_end = i + 1;
            let mut s = i;
            while s > 0 && bytes[s - 1] != b'\n' {
                s -= 1;
            }
            cached_line_start = s;
        }
        if is_quoted_on_line(bytes, cached_line_start, i) {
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
}
