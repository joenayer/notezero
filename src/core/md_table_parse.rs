//! Zero-crate, zero-unsafe GFM Markdown table scanner and parser extracted from
//! `md_table_edit.rs` (Rule 161).

use super::{TableAlign, MAX_TABLE_EDIT_BYTES};
use crate::core::code_assist::clamp_char_boundary;

pub(super) const MAX_TABLE_ROWS: usize = 512;
pub(super) const MAX_TABLE_COLS: usize = 32;

#[derive(Debug, Clone)]
pub(super) struct LineSpan {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) raw_end: usize,
}

#[derive(Debug, Clone)]
pub(super) struct ParsedTable {
    pub(super) lines: Vec<LineSpan>, // [0]=header, [1]=separator, [2..]=body
    pub(super) aligns: Vec<TableAlign>,
    pub(super) caret_row: usize,
    pub(super) caret_col: usize,
    pub(super) col_count: usize,
}

fn find_closing_backticks(bytes: &[u8], start: usize, run: usize) -> Option<usize> {
    let mut j = start;
    while j < bytes.len() {
        if bytes[j] == b'`' {
            let cl = bytes[j..].iter().take_while(|&&c| c == b'`').count();
            if cl == run {
                return Some(j + cl);
            }
            j += cl;
        } else {
            j += 1;
        }
    }
    None
}

/// Splits a pipe-table row into `(start_rel, end_rel)` byte ranges, ignoring `\|` and `` `...` ``.
pub(super) fn split_row_cell_ranges(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut pipes: Vec<usize> = Vec::new();
    let mut i = 0usize;
    while i < len {
        match bytes[i] {
            b'\\' if i + 1 < len => i += 2,
            b'`' => {
                let run = bytes[i..].iter().take_while(|&&c| c == b'`').count();
                i = find_closing_backticks(bytes, i + run, run).unwrap_or(i + run);
            }
            b'|' => {
                pipes.push(i);
                i += 1;
            }
            _ => i += 1,
        }
    }
    if pipes.is_empty() {
        return Vec::new();
    }
    let trim_start = bytes
        .iter()
        .position(|&b| b != b' ' && b != b'\t')
        .unwrap_or(len);
    let trim_end = bytes
        .iter()
        .rposition(|&b| b != b' ' && b != b'\t')
        .map_or(0, |p| p + 1);
    let has_leading = pipes.first().copied() == Some(trim_start);
    let has_trailing = pipes.last().copied().map(|p| p + 1) == Some(trim_end) && pipes.len() >= 2;
    let mut out: Vec<(usize, usize)> = Vec::new();
    if !has_leading {
        out.push((trim_start, pipes[0]));
    }
    for w in pipes.windows(2) {
        out.push((w[0] + 1, w[1]));
    }
    if !has_trailing {
        if let Some(&last_p) = pipes.last().filter(|&&p| p < trim_end) {
            out.push((last_p + 1, trim_end));
        }
    }
    out
}

pub(super) fn parse_separator_row(line: &str) -> Option<Vec<TableAlign>> {
    let ranges = split_row_cell_ranges(line);
    if ranges.is_empty() || ranges.len() > MAX_TABLE_COLS {
        return None;
    }
    let mut aligns = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        let cell = line.get(s..e)?.trim();
        let lc = cell.starts_with(':');
        let rc = cell.ends_with(':');
        let core = cell.strip_prefix(':').unwrap_or(cell);
        let core = core.strip_suffix(':').unwrap_or(core);
        if core.is_empty() || !core.bytes().all(|b| b == b'-') {
            return None;
        }
        aligns.push(match (lc, rc) {
            (true, true) => TableAlign::Center,
            (false, true) => TableAlign::Right,
            _ => TableAlign::Left,
        });
    }
    Some(aligns)
}

pub(super) fn looks_like_table_row(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.contains('|') && !split_row_cell_ranges(line).is_empty()
}

pub(super) fn collect_line_spans(text: &str) -> Vec<LineSpan> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let end = i - usize::from(i > start && bytes[i - 1] == b'\r');
            out.push(LineSpan {
                start,
                end,
                raw_end: i + 1,
            });
            start = i + 1;
        }
    }
    if start < bytes.len() || out.is_empty() {
        let end = bytes.len() - usize::from(bytes.len() > start && bytes[bytes.len() - 1] == b'\r');
        out.push(LineSpan {
            start,
            end,
            raw_end: bytes.len(),
        });
    }
    out
}

pub(super) fn is_line_inside_fence(text: &str, lines: &[LineSpan], target_line: usize) -> bool {
    let mut open: Option<(u8, usize)> = None;
    for (idx, sp) in lines.iter().enumerate() {
        if idx == target_line {
            return open.is_some();
        }
        let line = &text[sp.start..sp.end];
        let trimmed = line.trim_start_matches(' ');
        if line.len() - trimmed.len() > 3 {
            continue;
        }
        let b = trimmed.as_bytes();
        if !b.is_empty() && (b[0] == b'`' || b[0] == b'~') {
            let ch = b[0];
            let count = b.iter().take_while(|&&c| c == ch).count();
            if count < 3 {
                continue;
            }
            let rest = &trimmed[count..];
            match open {
                None if ch == b'~' || !rest.contains('`') => open = Some((ch, count)),
                Some((och, oc)) if ch == och && count >= oc && rest.trim().is_empty() => {
                    open = None;
                }
                _ => {}
            }
        }
    }
    false
}

pub(super) fn parse_table_at(text: &str, caret_byte: usize) -> Option<ParsedTable> {
    if text.is_empty() || text.len() > MAX_TABLE_EDIT_BYTES {
        return None;
    }
    let caret = clamp_char_boundary(text, caret_byte);
    let lines = collect_line_spans(text);
    let cur_idx = lines
        .iter()
        .position(|sp| caret >= sp.start && caret < sp.raw_end || caret == sp.end)?;
    if !looks_like_table_row(&text[lines[cur_idx].start..lines[cur_idx].end])
        || is_line_inside_fence(text, &lines, cur_idx)
    {
        return None;
    }
    let mut top = cur_idx;
    while top > 0 && cur_idx - top < MAX_TABLE_ROWS {
        if !looks_like_table_row(&text[lines[top - 1].start..lines[top - 1].end]) {
            break;
        }
        top -= 1;
    }
    let mut bot = cur_idx;
    while bot + 1 < lines.len() && bot - top + 1 < MAX_TABLE_ROWS {
        if !looks_like_table_row(&text[lines[bot + 1].start..lines[bot + 1].end]) {
            break;
        }
        bot += 1;
    }
    if bot - top + 1 < 2 {
        return None;
    }
    let aligns = parse_separator_row(&text[lines[top + 1].start..lines[top + 1].end])?;
    let header_cols = split_row_cell_ranges(&text[lines[top].start..lines[top].end]).len();
    if header_cols == 0 {
        return None;
    }
    let table_lines: Vec<LineSpan> = lines[top..=bot].to_vec();
    let mut col_count = aligns.len().max(header_cols);
    for (r_idx, sp) in table_lines.iter().enumerate() {
        if r_idx != 1 {
            col_count = col_count.max(split_row_cell_ranges(&text[sp.start..sp.end]).len());
        }
    }
    col_count = col_count.min(MAX_TABLE_COLS);
    let caret_row = cur_idx - top;
    let cur_line = &text[table_lines[caret_row].start..table_lines[caret_row].end];
    let rel_caret = caret.saturating_sub(table_lines[caret_row].start);
    let mut caret_col = 0usize;
    for (ci, &(_, ce)) in split_row_cell_ranges(cur_line).iter().enumerate() {
        if rel_caret <= ce {
            caret_col = ci;
            break;
        }
        caret_col = ci + 1;
    }
    Some(ParsedTable {
        lines: table_lines,
        aligns,
        caret_row,
        caret_col: caret_col.min(col_count.saturating_sub(1)),
        col_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_161_md_table_parse_escaped_pipes_fences_and_aligns() {
        // Escaped pipes and inline code spans do not split cells.
        let row = r"| a\|b | `c|d` | ``e|f`` |";
        let ranges = split_row_cell_ranges(row);
        assert_eq!(ranges.len(), 3);
        assert_eq!(row[ranges[0].0..ranges[0].1].trim(), r"a\|b");
        assert_eq!(row[ranges[1].0..ranges[1].1].trim(), "`c|d`");
        assert_eq!(row[ranges[2].0..ranges[2].1].trim(), "``e|f``");

        // Separator alignments and invalid separators.
        assert_eq!(
            parse_separator_row("| :--- | :---: | ---: | --- |"),
            Some(vec![
                TableAlign::Left,
                TableAlign::Center,
                TableAlign::Right,
                TableAlign::Left,
            ])
        );
        assert_eq!(parse_separator_row("| : | --- |"), None);
        assert_eq!(parse_separator_row("| abc | --- |"), None);

        // Fenced code blocks suppress table detection; CRLF spans parse cleanly.
        let fenced = "```md\r\n| A | B |\r\n|---|---|\r\n| 1 | 2 |\r\n```\r\n| X | Y |\r\n|:---:|---:|\r\n| 9 | 8 |";
        let fenced_pos = fenced.find("| 1 |").unwrap_or(0);
        assert!(parse_table_at(fenced, fenced_pos).is_none());

        let live_pos = fenced.find("| 9 |").unwrap_or(0) + 6;
        let parsed = parse_table_at(fenced, live_pos);
        assert!(parsed.is_some());
        if let Some(tbl) = parsed {
            assert_eq!(tbl.col_count, 2);
            assert_eq!(tbl.caret_row, 2);
            assert_eq!(tbl.caret_col, 1);
            assert_eq!(tbl.aligns, vec![TableAlign::Center, TableAlign::Right]);
        }
    }
}
