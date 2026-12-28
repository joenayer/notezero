//! Zero-crate, zero-unsafe Typora-style interactive Markdown (GFM) table editing.
//! Pure text-to-edit operations shared by Win32 (`RICHEDIT50W`) and Linux (GTK 3):
//! `insert_markdown_table`, `table_tab_navigate`, `table_smart_enter`,
//! `format_markdown_table`, `table_add_row_below`, `table_add_col_right`, `table_cycle_col_align`.

#[path = "md_table_parse.rs"]
mod parse;

use parse::{parse_table_at, split_row_cell_ranges, LineSpan, ParsedTable, MAX_TABLE_COLS};

/// Maximum document byte size for full-table fenced-block scan (256 KiB).
pub const MAX_TABLE_EDIT_BYTES: usize = 262_144;

/// Column alignment in a GFM Markdown table separator row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableAlign {
    Left,
    Center,
    Right,
}

impl TableAlign {
    fn next(self) -> Self {
        match self {
            Self::Left => Self::Center,
            Self::Center => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Atomic text edit + resulting UTF-8 byte selection range in the updated document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableEdit {
    pub replace_start: usize,
    pub replace_end: usize,
    pub replacement: String,
    pub select_start: usize,
    pub select_end: usize,
}

fn push_rep(out: &mut String, ch: char, count: usize) {
    out.extend(std::iter::repeat_n(ch, count));
}

fn push_usize(out: &mut String, mut n: usize) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    if n == 0 {
        out.push('0');
        return;
    }
    while n > 0 && i > 0 {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    if let Ok(s) = std::str::from_utf8(&buf[i..]) {
        out.push_str(s);
    }
}

fn nav_only(s: usize, e: usize) -> TableEdit {
    TableEdit {
        replace_start: s,
        replace_end: s,
        replacement: String::new(),
        select_start: s,
        select_end: e,
    }
}

/// Generates an aligned GFM Markdown table template, returning `(markdown, sel_start, sel_end)` selecting `"Header 1"`.
pub fn insert_markdown_table(cols: usize, rows: usize) -> (String, usize, usize) {
    let (cols, rows) = (cols.clamp(1, 12), rows.clamp(1, 50));
    let header = (0..cols)
        .map(|c| {
            let mut s = String::from("Header ");
            push_usize(&mut s, c + 1);
            s
        })
        .collect();
    let mut data = Vec::with_capacity(rows + 1);
    data.push(header);
    data.resize_with(rows + 1, || vec![String::new(); cols]);
    render_table(&data, &vec![TableAlign::Left; cols], 0, 0, "\n")
}

/// Fast check for whether `caret_byte` lies inside an active (non-fenced) GFM Markdown table.
pub fn is_in_markdown_table(text: &str, caret_byte: usize) -> bool {
    parse_table_at(text, caret_byte).is_some()
}

fn existing_cell_selection(text: &str, sp: &LineSpan, col: usize) -> (usize, usize) {
    let line = &text[sp.start..sp.end];
    if let Some(&(cs, ce)) = split_row_cell_ranges(line).get(col) {
        let slice = &line[cs..ce];
        let trimmed = slice.trim();
        if trimmed.is_empty() {
            let p = sp.start + cs + usize::from(slice.starts_with(' '));
            (p, p)
        } else {
            let s = sp.start + cs + (slice.len() - slice.trim_start().len());
            (s, s + trimmed.len())
        }
    } else {
        (sp.end, sp.end)
    }
}

fn extract_rows(text: &str, tbl: &ParsedTable) -> Vec<Vec<String>> {
    let mut rows = Vec::with_capacity(tbl.lines.len());
    for (r_idx, sp) in tbl.lines.iter().enumerate() {
        if r_idx == 1 {
            continue;
        }
        let line = &text[sp.start..sp.end];
        let cells = split_row_cell_ranges(line);
        let row = (0..tbl.col_count)
            .map(|c| {
                cells
                    .get(c)
                    .and_then(|&(s, e)| line.get(s..e))
                    .map_or("", str::trim)
                    .to_owned()
            })
            .collect();
        rows.push(row);
    }
    rows
}

fn render_table(
    rows: &[Vec<String>],
    aligns: &[TableAlign],
    target_row: usize,
    target_col: usize,
    newline: &str,
) -> (String, usize, usize) {
    let cols = rows.first().map_or(1, Vec::len).max(1);
    let mut widths = vec![3usize; cols];
    for row in rows {
        for (c, cell) in row.iter().enumerate().take(cols) {
            widths[c] = widths[c].max(cell.chars().count());
        }
    }
    let mut out = String::new();
    let (mut sel_s, mut sel_e) = (0usize, 0usize);
    for (r_idx, row) in rows.iter().enumerate() {
        if r_idx > 0 {
            out.push_str(newline);
        }
        out.push('|');
        for (c, &w) in widths.iter().enumerate() {
            let cell = row.get(c).map_or("", String::as_str);
            out.push(' ');
            let cs = out.len();
            out.push_str(cell);
            if r_idx == target_row && c == target_col {
                sel_s = cs;
                sel_e = out.len();
            }
            push_rep(&mut out, ' ', w.saturating_sub(cell.chars().count()));
            out.push_str(" |");
        }
        if r_idx == 0 {
            out.push_str(newline);
            out.push('|');
            for (c, &w) in widths.iter().enumerate() {
                out.push(' ');
                match aligns.get(c).copied().unwrap_or(TableAlign::Left) {
                    TableAlign::Left => push_rep(&mut out, '-', w),
                    TableAlign::Center => {
                        out.push(':');
                        push_rep(&mut out, '-', w.saturating_sub(2).max(1));
                        out.push(':');
                    }
                    TableAlign::Right => {
                        push_rep(&mut out, '-', w.saturating_sub(1).max(2));
                        out.push(':');
                    }
                }
                out.push_str(" |");
            }
        }
    }
    (out, sel_s, sel_e)
}

fn build_replace_edit(
    tbl: &ParsedTable,
    rows: &[Vec<String>],
    aligns: &[TableAlign],
    target_row: usize,
    target_col: usize,
) -> TableEdit {
    let start = tbl.lines.first().map_or(0, |s| s.start);
    let end = tbl.lines.last().map_or(start, |s| s.end);
    let nl = if tbl.lines.first().is_some_and(|s| s.raw_end - s.end == 2) {
        "\r\n"
    } else {
        "\n"
    };
    let (replacement, rs, re) = render_table(rows, aligns, target_row, target_col, nl);
    TableEdit {
        replace_start: start,
        replace_end: end,
        replacement,
        select_start: start + rs,
        select_end: start + re,
    }
}

/// Typora-style `Tab` (`reverse == false`) / `Shift+Tab` (`reverse == true`) inside a Markdown table.
pub fn table_tab_navigate(text: &str, caret_byte: usize, reverse: bool) -> Option<TableEdit> {
    let tbl = parse_table_at(text, caret_byte)?;
    let last_col = tbl.col_count.saturating_sub(1);
    if reverse {
        let (tr, tc) = match (tbl.caret_row, tbl.caret_col) {
            (1, _) | (2, 0) => (0, last_col),
            (0, 0) => (0, 0),
            (r, c) if c > 0 => (r, c - 1),
            (r, _) => (r - 1, last_col),
        };
        let (s, e) = existing_cell_selection(text, &tbl.lines[tr], tc);
        return Some(nav_only(s, e));
    }
    let next = if tbl.caret_row == 1 && tbl.lines.len() > 2 {
        Some((2, 0))
    } else if tbl.caret_row != 1 && tbl.caret_col < last_col {
        Some((tbl.caret_row, tbl.caret_col + 1))
    } else if tbl.caret_row != 1 && tbl.caret_row + 1 < tbl.lines.len() {
        let nr = if tbl.caret_row == 0 {
            2
        } else {
            tbl.caret_row + 1
        };
        (nr < tbl.lines.len() && nr != 1).then_some((nr, 0))
    } else {
        None
    };
    if let Some((nr, nc)) = next {
        let (s, e) = existing_cell_selection(text, &tbl.lines[nr], nc);
        return Some(nav_only(s, e));
    }
    let mut rows = extract_rows(text, &tbl);
    rows.push(vec![String::new(); tbl.col_count]);
    Some(build_replace_edit(
        &tbl,
        &rows,
        &tbl.aligns,
        rows.len() - 1,
        0,
    ))
}

/// Typora-style smart `Enter` inside a Markdown table (new row below, or exit on empty body row).
pub fn table_smart_enter(text: &str, caret_byte: usize) -> Option<TableEdit> {
    let tbl = parse_table_at(text, caret_byte)?;
    let mut rows = extract_rows(text, &tbl);
    if tbl.caret_row <= 1 {
        if rows.len() > 1 {
            let (s, e) = existing_cell_selection(text, &tbl.lines[2], 0);
            return Some(nav_only(s, e));
        }
        rows.push(vec![String::new(); tbl.col_count]);
        return Some(build_replace_edit(&tbl, &rows, &tbl.aligns, 1, 0));
    }
    let data_idx = tbl.caret_row - 1;
    if rows
        .get(data_idx)
        .is_some_and(|r| r.iter().all(|c| c.trim().is_empty()))
    {
        let sp = &tbl.lines[tbl.caret_row];
        return Some(TableEdit {
            replace_start: sp.start,
            replace_end: sp.end,
            replacement: String::new(),
            select_start: sp.start,
            select_end: sp.start,
        });
    }
    let ins = (data_idx + 1).min(rows.len());
    rows.insert(ins, vec![String::new(); tbl.col_count]);
    Some(build_replace_edit(&tbl, &rows, &tbl.aligns, ins, 0))
}

fn caret_data_row(tbl: &ParsedTable, rows_len: usize) -> usize {
    tbl.caret_row
        .saturating_sub(usize::from(tbl.caret_row > 1))
        .min(rows_len.saturating_sub(1))
}

/// Pretty-formats the Markdown table under `caret_byte`, preserving alignments and cursor cell.
pub fn format_markdown_table(text: &str, caret_byte: usize) -> Option<TableEdit> {
    let tbl = parse_table_at(text, caret_byte)?;
    let rows = extract_rows(text, &tbl);
    Some(build_replace_edit(
        &tbl,
        &rows,
        &tbl.aligns,
        caret_data_row(&tbl, rows.len()),
        tbl.caret_col,
    ))
}

/// Inserts a new blank row directly below the caret's current row in the Markdown table.
pub fn table_add_row_below(text: &str, caret_byte: usize) -> Option<TableEdit> {
    let tbl = parse_table_at(text, caret_byte)?;
    let mut rows = extract_rows(text, &tbl);
    let ins = if tbl.caret_row <= 1 {
        1
    } else {
        tbl.caret_row.min(rows.len())
    };
    rows.insert(ins, vec![String::new(); tbl.col_count]);
    Some(build_replace_edit(&tbl, &rows, &tbl.aligns, ins, 0))
}

/// Inserts a new column immediately to the right of the caret's current column.
pub fn table_add_col_right(text: &str, caret_byte: usize) -> Option<TableEdit> {
    let tbl = parse_table_at(text, caret_byte)?;
    if tbl.col_count >= MAX_TABLE_COLS {
        return None;
    }
    let mut rows = extract_rows(text, &tbl);
    let ic = (tbl.caret_col + 1).min(tbl.col_count);
    for (r_idx, row) in rows.iter_mut().enumerate() {
        let mut s = String::new();
        if r_idx == 0 {
            s.push_str("Col ");
            push_usize(&mut s, ic + 1);
        }
        row.insert(ic, s);
    }
    let mut aligns = tbl.aligns.clone();
    aligns.resize(tbl.col_count, TableAlign::Left);
    aligns.insert(ic, TableAlign::Left);
    Some(build_replace_edit(
        &tbl,
        &rows,
        &aligns,
        caret_data_row(&tbl, rows.len()),
        ic,
    ))
}

/// Cycles the alignment (`Left -> Center -> Right -> Left`) of the caret's column and formats the table.
pub fn table_cycle_col_align(text: &str, caret_byte: usize) -> Option<TableEdit> {
    let tbl = parse_table_at(text, caret_byte)?;
    let rows = extract_rows(text, &tbl);
    let mut aligns = tbl.aligns.clone();
    aligns.resize(tbl.col_count, TableAlign::Left);
    if let Some(slot) = aligns.get_mut(tbl.caret_col) {
        *slot = slot.next();
    }
    Some(build_replace_edit(
        &tbl,
        &rows,
        &aligns,
        caret_data_row(&tbl, rows.len()),
        tbl.caret_col,
    ))
}
