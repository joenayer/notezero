//! Typora-style Markdown list `Tab`/`Shift+Tab` indent/outdent with ordered-list auto-renumbering,
//! ordered-list `Enter` renumbering, and Notepad++-style multi-line block `Tab`/`Shift+Tab`
//! indent/outdent. Pure safe Rust returning `TableEdit` so Win32 and GTK share one edit path.

use crate::core::code_assist::clamp_char_boundary;
use crate::core::md_live::{is_inside_code_fence, parse_fence};
use crate::core::md_table_edit::{TableEdit, MAX_TABLE_EDIT_BYTES};

const MD_INDENT_STEP: usize = 2;
const CODE_INDENT_STEP: usize = 4;
const MAX_LIST_INDENT: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListMarker {
    Unordered,
    Ordered { digits_len: usize, delim: u8 },
}

struct LineParts {
    bq_len: usize,
    bq_depth: u16,
    ws_bytes: usize,
    marker: Option<ListMarker>,
}

fn sub(s: &str, a: usize, b: usize) -> &str {
    s.get(a..b).unwrap_or("")
}

fn noop_edit(s: usize, e: usize) -> TableEdit {
    TableEdit {
        replace_start: s,
        replace_end: s,
        replacement: String::new(),
        select_start: s,
        select_end: e,
    }
}

fn push_or_replace(
    stack: &mut [LevelState; 18],
    depth: &mut usize,
    same_top: bool,
    st: LevelState,
) {
    let idx = if same_top { *depth - 1 } else { *depth };
    if let Some(slot) = stack.get_mut(idx) {
        *slot = st;
        if !same_top {
            *depth += 1;
        }
    }
}

fn count_ws(b: &[u8]) -> usize {
    let mut i = 0;
    while matches!(b.get(i), Some(b' ' | b'\t')) {
        i += 1;
    }
    i
}

#[inline(never)]
fn line_bounds(s: &str, pos: usize) -> (usize, usize) {
    let ls = sub(s, 0, pos).rfind('\n').map_or(0, |i| i + 1);
    let le = sub(s, pos, s.len())
        .find('\n')
        .map_or(s.len(), |off| pos + off);
    (ls, le)
}

#[inline(never)]
fn parse_line_parts(raw: &str) -> LineParts {
    let lb = raw.trim_end_matches('\r').as_bytes();
    let (mut bq_len, mut bq_depth) = (0usize, 0u16);
    while bq_len < lb.len() {
        let rest = lb.get(bq_len..).unwrap_or(&[]);
        let ws = count_ws(rest);
        if rest.get(ws) != Some(&b'>') {
            break;
        }
        bq_depth = bq_depth.saturating_add(1);
        bq_len += ws + 1 + usize::from(rest.get(ws + 1) == Some(&b' '));
    }
    let after = lb.get(bq_len..).unwrap_or(&[]);
    let ws_bytes = count_ws(after);
    let b = after.get(ws_bytes..).unwrap_or(&[]);
    let marker = if matches!(b.first(), Some(b'-' | b'*' | b'+'))
        && matches!(b.get(1), Some(b' ' | b'\t'))
    {
        Some(ListMarker::Unordered)
    } else {
        let mut d = 0usize;
        while b.get(d).is_some_and(u8::is_ascii_digit) {
            d += 1;
        }
        match b.get(d).copied() {
            Some(delim @ (b'.' | b')'))
                if (1..=9).contains(&d) && matches!(b.get(d + 1), Some(b' ' | b'\t')) =>
            {
                Some(ListMarker::Ordered {
                    digits_len: d,
                    delim,
                })
            }
            _ => None,
        }
    };
    LineParts {
        bq_len,
        bq_depth,
        ws_bytes,
        marker,
    }
}

fn indent_cols(ws: &str) -> u16 {
    ws.bytes().fold(0u16, |acc, b| {
        acc.saturating_add(if b == b'\t' { 4 } else { 1 })
    })
}

fn leading_outdent_bytes(s: &str, max_spaces: usize) -> usize {
    let b = s.as_bytes();
    if b.first() == Some(&b'\t') {
        return 1;
    }
    let mut i = 0;
    while i < max_spaces && b.get(i) == Some(&b' ') {
        i += 1;
    }
    i
}

fn fmt_u32_buf(buf: &mut [u8; 12], mut n: u32) -> &str {
    let mut i = buf.len();
    loop {
        i -= 1;
        if let Some(slot) = buf.get_mut(i) {
            *slot = b'0' + (n % 10) as u8;
        }
        n /= 10;
        if n == 0 {
            break;
        }
    }
    std::str::from_utf8(buf.get(i..).unwrap_or(b"1")).unwrap_or("1")
}

fn is_list_block_line(raw: &str) -> bool {
    let line = raw.trim_end_matches('\r');
    let trimmed = line.trim();
    if trimmed.is_empty() || parse_fence(trimmed).is_some() {
        return false;
    }
    let p = parse_line_parts(line);
    p.marker.is_some() || indent_cols(sub(line, p.bq_len, p.bq_len + p.ws_bytes)) >= 2
}

fn expand_list_block(text: &str, start_line: usize, end_line_excl: usize) -> (usize, usize) {
    let mut b_start = start_line;
    while b_start > 0 {
        let prev_end = b_start - 1;
        let (prev_start, _) = line_bounds(text, prev_end);
        if !is_list_block_line(sub(text, prev_start, prev_end)) {
            break;
        }
        b_start = prev_start;
    }
    let mut b_end = end_line_excl;
    while b_end < text.len() {
        let next_start = b_end + usize::from(text.as_bytes().get(b_end) == Some(&b'\n'));
        if next_start >= text.len() {
            break;
        }
        let (_, next_end) = line_bounds(text, next_start);
        if !is_list_block_line(sub(text, next_start, next_end)) {
            break;
        }
        b_end = next_end;
    }
    (b_start, b_end)
}

#[inline(never)]
fn map_pos_in_line(
    pos: usize,
    ls: usize,
    out_ls: usize,
    op_pos: usize,
    del: usize,
    ins: usize,
) -> usize {
    if pos <= op_pos {
        out_ls + pos.saturating_sub(ls)
    } else if pos < op_pos + del {
        out_ls + op_pos.saturating_sub(ls) + pos.saturating_sub(op_pos).min(ins)
    } else {
        out_ls + op_pos.saturating_sub(ls) + ins + pos.saturating_sub(op_pos + del)
    }
}

#[derive(Clone, Copy, Default)]
struct LevelState {
    bq_depth: u16,
    indent: u16,
    next_num: u32,
    delim: u8,
    ordered: bool,
}

fn mk_level(bq_depth: u16, indent: u16, next_num: u32, delim: u8, ordered: bool) -> LevelState {
    LevelState {
        bq_depth,
        indent,
        next_num,
        delim,
        ordered,
    }
}

fn renumber_ordered_lists_in_block(
    block: &str,
    sel_s: usize,
    sel_e: usize,
) -> (String, usize, usize, bool) {
    let mut stack = [LevelState::default(); 18];
    let mut depth = 0usize;
    let mut in_fence: Option<(u8, usize)> = None;
    let mut out = String::with_capacity(block.len() + 16);
    let (mut new_s, mut new_e) = (sel_s, sel_e);
    let (mut s_done, mut e_done, mut changed) = (false, false, false);
    let mut num_buf = [0u8; 12];
    let mut ls = 0usize;
    while ls < block.len() {
        let nl_rel = sub(block, ls, block.len()).find('\n');
        let le = nl_rel.map_or(block.len(), |off| ls + off + 1);
        let content_end = nl_rel.map_or(block.len(), |off| ls + off);
        let line = sub(block, ls, content_end).trim_end_matches('\r');
        let trimmed = line.trim_start_matches([' ', '\t']);
        let out_ls = out.len();
        let mut op = (ls, 0usize, 0usize);
        let mut wrote = false;
        if let Some((f_ch, f_len)) = in_fence {
            if parse_fence(trimmed).is_some_and(|(c, n)| {
                c == f_ch && n >= f_len && sub(trimmed, n, trimmed.len()).trim().is_empty()
            }) {
                in_fence = None;
                depth = 0;
            }
        } else if let Some(fence) = parse_fence(trimmed) {
            in_fence = Some(fence);
            depth = 0;
        } else if trimmed.is_empty() {
            depth = 0;
        } else {
            let p = parse_line_parts(line);
            let cols = indent_cols(sub(line, p.bq_len, p.bq_len + p.ws_bytes));
            if let Some(marker) = p.marker {
                while depth > 0 {
                    let top = stack.get(depth - 1).copied().unwrap_or_default();
                    if top.bq_depth > p.bq_depth
                        || (top.bq_depth == p.bq_depth && top.indent > cols)
                    {
                        depth -= 1;
                    } else {
                        break;
                    }
                }
                let top = depth.checked_sub(1).and_then(|i| stack.get(i)).copied();
                let same_top = top.is_some_and(|t| t.bq_depth == p.bq_depth && t.indent == cols);
                match marker {
                    ListMarker::Unordered => {
                        push_or_replace(
                            &mut stack,
                            &mut depth,
                            same_top,
                            mk_level(p.bq_depth, cols, 0, b'-', false),
                        );
                    }
                    ListMarker::Ordered { digits_len, delim } => {
                        let expected =
                            if same_top && top.is_some_and(|t| t.ordered && t.delim == delim) {
                                stack.get_mut(depth - 1).map_or(1, |slot| {
                                    let n = slot.next_num;
                                    slot.next_num = n.saturating_add(1);
                                    n
                                })
                            } else {
                                push_or_replace(
                                    &mut stack,
                                    &mut depth,
                                    same_top,
                                    mk_level(p.bq_depth, cols, 2, delim, true),
                                );
                                1
                            };
                        let num_start = ls + p.bq_len + p.ws_bytes;
                        let num_end = num_start + digits_len;
                        let num_str = fmt_u32_buf(&mut num_buf, expected);
                        if sub(block, num_start, num_end) != num_str {
                            changed = true;
                        }
                        out.push_str(sub(block, ls, num_start));
                        out.push_str(num_str);
                        out.push_str(sub(block, num_end, le));
                        op = (num_start, digits_len, num_str.len());
                        wrote = true;
                    }
                }
            } else if cols < 2 {
                depth = 0;
            }
        }
        if !wrote {
            out.push_str(sub(block, ls, le));
        }
        if !s_done && sel_s >= ls && sel_s < le {
            new_s = map_pos_in_line(sel_s, ls, out_ls, op.0, op.1, op.2);
            s_done = true;
        }
        if !e_done && sel_e >= ls && sel_e < le {
            new_e = map_pos_in_line(sel_e, ls, out_ls, op.0, op.1, op.2);
            e_done = true;
        }
        ls = le;
    }
    if !s_done && sel_s == block.len() {
        new_s = out.len();
    }
    if !e_done && sel_e == block.len() {
        new_e = out.len();
    }
    (out, new_s, new_e, changed)
}

#[inline(never)]
fn apply_with_md_renumber(text: &str, base: TableEdit) -> TableEdit {
    if is_inside_code_fence(text, base.replace_start) {
        return base;
    }
    let (touch_s, _) = line_bounds(text, base.replace_start);
    let end_probe = if base.replace_end > base.replace_start
        && text.as_bytes().get(base.replace_end - 1) == Some(&b'\n')
    {
        base.replace_end - 1
    } else {
        base.replace_end
    };
    let (_, touch_e) = line_bounds(text, end_probe);
    let (b_start, raw_b_end) = expand_list_block(text, touch_s, touch_e);
    let b_end = raw_b_end.max(base.replace_end);
    let mut spliced = String::with_capacity((b_end - b_start) + base.replacement.len());
    spliced.push_str(sub(text, b_start, base.replace_start));
    spliced.push_str(&base.replacement);
    spliced.push_str(sub(text, base.replace_end, b_end));
    let rel_s = base.select_start.saturating_sub(b_start).min(spliced.len());
    let rel_e = base.select_end.saturating_sub(b_start).min(spliced.len());
    let (renum, ns, ne, changed) = renumber_ordered_lists_in_block(&spliced, rel_s, rel_e);
    if !changed {
        return base;
    }
    TableEdit {
        replace_start: b_start,
        replace_end: b_end,
        replacement: renum,
        select_start: b_start + ns,
        select_end: b_start + ne,
    }
}

/// Computes a Typora-style 2-space indent (`reverse = false`) or outdent (`reverse = true`)
/// edit when the caret is on a Markdown list or checkbox line, automatically renumbering
/// sibling ordered-list items in the contiguous list block.
#[inline(never)]
pub fn markdown_list_tab_indent(text: &str, caret_byte: usize, reverse: bool) -> Option<TableEdit> {
    if text.len() > MAX_TABLE_EDIT_BYTES {
        return None;
    }
    let caret = clamp_char_boundary(text, caret_byte);
    let (line_start, line_end) = line_bounds(text, caret);
    let line = sub(text, line_start, line_end).trim_end_matches('\r');
    let p = parse_line_parts(line);
    p.marker?;
    let indent_pos = line_start + p.bq_len;
    let (rep_end, repl, next) = if !reverse {
        if p.ws_bytes >= MAX_LIST_INDENT {
            return Some(noop_edit(caret, caret));
        }
        let next = caret + usize::from(caret >= indent_pos) * MD_INDENT_STEP;
        (indent_pos, "  ".to_owned(), next)
    } else {
        let rem = leading_outdent_bytes(sub(line, p.bq_len, line.len()), MD_INDENT_STEP);
        if rem == 0 {
            return Some(noop_edit(caret, caret));
        }
        let next = map_pos_in_line(caret, line_start, line_start, indent_pos, rem, 0);
        (indent_pos + rem, String::new(), next)
    };
    Some(apply_with_md_renumber(
        text,
        TableEdit {
            replace_start: indent_pos,
            replace_end: rep_end,
            replacement: repl,
            select_start: next,
            select_end: next,
        },
    ))
}

/// Notepad++-style multi-line block `Tab` (`reverse = false`) / `Shift+Tab` (`reverse = true`)
/// indent/outdent that preserves the selection span across all selected lines. On Markdown files
/// (`is_markdown = true`), uses 2-space steps and auto-renumbers sibling ordered-list items.
#[inline(never)]
pub fn block_tab_indent(
    text: &str,
    sel_start: usize,
    sel_end: usize,
    reverse: bool,
    is_markdown: bool,
) -> Option<TableEdit> {
    if text.len() > MAX_TABLE_EDIT_BYTES {
        return None;
    }
    let s = clamp_char_boundary(text, sel_start.min(sel_end));
    let e = clamp_char_boundary(text, sel_start.max(sel_end));
    if s == e || !sub(text, s, e).contains('\n') {
        return None;
    }
    let (first_ls, _) = line_bounds(text, s);
    let block_end = if e > first_ls && text.as_bytes().get(e - 1) == Some(&b'\n') {
        e
    } else {
        line_bounds(text, e).1
    };
    let slice = sub(text, first_ls, block_end);
    let (unit, max_rem): (&str, usize) = if is_markdown {
        ("  ", MD_INDENT_STEP)
    } else {
        let uses_tabs = slice
            .split('\n')
            .map(|l| l.trim_end_matches('\r'))
            .find(|t| !t.is_empty())
            .is_some_and(|t| t.starts_with('\t'));
        (if uses_tabs { "\t" } else { "    " }, CODE_INDENT_STEP)
    };
    let mut out = String::with_capacity(slice.len() + 32);
    let (mut new_s, mut new_e) = (s, e);
    let (mut s_done, mut e_done, mut any_changed) = (false, false, false);
    let mut ls = first_ls;
    while ls < block_end {
        let nl_rel = sub(text, ls, block_end).find('\n');
        let le = nl_rel.map_or(block_end, |off| ls + off + 1);
        let content_end = nl_rel.map_or(block_end, |off| ls + off);
        let line = sub(text, ls, content_end).trim_end_matches('\r');
        let out_ls = first_ls + out.len();
        let (anchor, at_max_indent) = if is_markdown {
            let p = parse_line_parts(line);
            if p.marker.is_some() {
                (ls + p.bq_len, p.ws_bytes >= MAX_LIST_INDENT)
            } else {
                (ls, false)
            }
        } else {
            (ls, false)
        };
        let (op_pos, del_len, ins_len) = if !reverse {
            if line.is_empty() || at_max_indent {
                (ls, 0, 0)
            } else {
                any_changed = true;
                (anchor, 0, unit.len())
            }
        } else {
            let rem = leading_outdent_bytes(sub(text, anchor, content_end), max_rem);
            if rem > 0 {
                any_changed = true;
                (anchor, rem, 0)
            } else {
                (ls, 0, 0)
            }
        };
        out.push_str(sub(text, ls, op_pos));
        if ins_len > 0 {
            out.push_str(unit);
        }
        out.push_str(sub(text, op_pos + del_len, le));
        if !s_done && s >= ls && s < le {
            new_s = if s == first_ls {
                first_ls
            } else {
                map_pos_in_line(s, ls, out_ls, op_pos, del_len, ins_len)
            };
            s_done = true;
        }
        if !e_done && e >= ls && e < le {
            new_e = map_pos_in_line(e, ls, out_ls, op_pos, del_len, ins_len);
            e_done = true;
        }
        ls = le;
    }
    if !s_done && s == block_end {
        new_s = first_ls + out.len();
    }
    if !e_done && e == block_end {
        new_e = first_ls + out.len();
    }
    if !any_changed {
        return Some(noop_edit(s, e));
    }
    let base = TableEdit {
        replace_start: first_ls,
        replace_end: block_end,
        replacement: out,
        select_start: new_s,
        select_end: new_e,
    };
    Some(if is_markdown {
        apply_with_md_renumber(text, base)
    } else {
        base
    })
}

/// Typora-style `Enter` on a non-empty Markdown ordered-list item when sibling ordered items
/// follow in the same contiguous list block: inserts the next item and renumbers all following
/// siblings atomically.
#[inline(never)]
pub fn markdown_ordered_enter_edit(text: &str, caret_byte: usize) -> Option<TableEdit> {
    if text.len() > MAX_TABLE_EDIT_BYTES {
        return None;
    }
    let caret = clamp_char_boundary(text, caret_byte);
    if is_inside_code_fence(text, caret) {
        return None;
    }
    let (ls, le) = line_bounds(text, caret);
    let line = sub(text, ls, le).trim_end_matches('\r');
    let p = parse_line_parts(line);
    let Some(ListMarker::Ordered { digits_len, delim }) = p.marker else {
        return None;
    };
    let marker_rel = p.bq_len + p.ws_bytes + digits_len + 2;
    if caret < ls + marker_rel || sub(line, marker_rel, line.len()).trim().is_empty() {
        return None;
    }
    let (_, b_end) = expand_list_block(text, ls, le);
    if le >= b_end {
        return None;
    }
    let mut tail_has_ordered = false;
    for l in sub(text, le + 1, b_end).split('\n') {
        if matches!(parse_line_parts(l).marker, Some(ListMarker::Ordered { .. })) {
            tail_has_ordered = true;
            break;
        }
    }
    if !tail_has_ordered {
        return None;
    }
    let mut ins = String::with_capacity(p.bq_len + p.ws_bytes + 4);
    ins.push('\n');
    ins.push_str(sub(line, 0, p.bq_len + p.ws_bytes));
    ins.push('1');
    ins.push(delim as char);
    ins.push(' ');
    let next_caret = caret + ins.len();
    Some(apply_with_md_renumber(
        text,
        TableEdit {
            replace_start: caret,
            replace_end: caret,
            replacement: ins,
            select_start: next_caret,
            select_end: next_caret,
        },
    ))
}
