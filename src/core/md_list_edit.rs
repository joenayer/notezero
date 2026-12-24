//! Typora-style `Tab` / `Shift+Tab` indent and outdent for Markdown bullet, task-checkbox,
//! and numbered list items. Pure safe Rust returning `TableEdit` so Win32 and GTK reuse
//! their existing edit-application plumbing with near-zero binary overhead.

use crate::core::code_assist::clamp_char_boundary;
use crate::core::md_table_edit::{TableEdit, MAX_TABLE_EDIT_BYTES};

const INDENT_STEP: usize = 2;
const MAX_LIST_INDENT: usize = 32;

/// Returns `true` if `trimmed` begins with a Markdown unordered (`- `, `* `, `+ `),
/// task checkbox (`- [ ] `, `- [x] `), or ordered (`1. `, `1) `) list marker.
fn is_markdown_list_marker(trimmed: &str) -> bool {
    let b = trimmed.as_bytes();
    if b.len() >= 2 && matches!(b[0], b'-' | b'*' | b'+') && matches!(b[1], b' ' | b'\t') {
        return true;
    }
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    digits > 0
        && digits <= 9
        && b.len() > digits + 1
        && matches!(b[digits], b'.' | b')')
        && matches!(b[digits + 1], b' ' | b'\t')
}

/// Computes a Typora-style 2-space indent (`reverse = false`) or outdent (`reverse = true`)
/// edit when the caret is on a Markdown list or checkbox line. Returns `None` on non-list
/// lines or buffers exceeding `MAX_TABLE_EDIT_BYTES`.
pub fn markdown_list_tab_indent(text: &str, caret_byte: usize, reverse: bool) -> Option<TableEdit> {
    if text.len() > MAX_TABLE_EDIT_BYTES {
        return None;
    }
    let caret = clamp_char_boundary(text, caret_byte);
    let line_start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[caret..]
        .find('\n')
        .map_or(text.len(), |off| caret + off);
    let line = text[line_start..line_end].trim_end_matches('\r');

    // Skip optional leading blockquote prefix(es) like `> ` or `> > `.
    let mut prefix_len = 0usize;
    while prefix_len < line.len() {
        let rest = &line[prefix_len..];
        let ws = rest
            .bytes()
            .take_while(|&b| b == b' ' || b == b'\t')
            .count();
        if rest.as_bytes().get(ws) == Some(&b'>') {
            prefix_len += ws + 1;
            if rest.as_bytes().get(ws + 1) == Some(&b' ') {
                prefix_len += 1;
            }
        } else {
            break;
        }
    }

    let after_quote = &line[prefix_len..];
    let ws_bytes = after_quote
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let trimmed = &after_quote[ws_bytes..];
    if !is_markdown_list_marker(trimmed) {
        return None;
    }

    let indent_pos = line_start + prefix_len;
    if !reverse {
        if ws_bytes >= MAX_LIST_INDENT {
            return Some(TableEdit {
                replace_start: caret,
                replace_end: caret,
                replacement: String::new(),
                select_start: caret,
                select_end: caret,
            });
        }
        let next_caret = if caret >= indent_pos {
            caret + INDENT_STEP
        } else {
            caret
        };
        return Some(TableEdit {
            replace_start: indent_pos,
            replace_end: indent_pos,
            replacement: "  ".to_owned(),
            select_start: next_caret,
            select_end: next_caret,
        });
    }

    // Shift+Tab: remove 1 leading tab or up to 2 leading spaces at `indent_pos`.
    let rem = if after_quote.starts_with('\t') {
        1
    } else {
        after_quote
            .bytes()
            .take(INDENT_STEP)
            .take_while(|&b| b == b' ')
            .count()
    };
    if rem == 0 {
        return Some(TableEdit {
            replace_start: caret,
            replace_end: caret,
            replacement: String::new(),
            select_start: caret,
            select_end: caret,
        });
    }
    let next_caret = if caret <= indent_pos {
        caret
    } else if caret < indent_pos + rem {
        indent_pos
    } else {
        caret - rem
    };
    Some(TableEdit {
        replace_start: indent_pos,
        replace_end: indent_pos + rem,
        replacement: String::new(),
        select_start: next_caret,
        select_end: next_caret,
    })
}
