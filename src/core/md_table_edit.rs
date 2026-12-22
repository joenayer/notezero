//! Zero-crate, zero-unsafe Typora-style interactive Markdown (GFM) table editing.
//!
//! Pure text-to-edit operations shared by Win32 (`RICHEDIT50W`) and Linux (GTK 3):
//! `insert_markdown_table`, `table_tab_navigate`, `table_smart_enter`,
//! `format_markdown_table`, `table_add_row_below`, `table_add_col_right`, `table_cycle_col_align`.

/// Maximum document byte size for full-table fenced-block scan (256 KiB).
pub const MAX_TABLE_EDIT_BYTES: usize = 262_144;
const MAX_TABLE_ROWS: usize = 512;
const MAX_TABLE_COLS: usize = 32;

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

#[derive(Debug, Clone)]
struct LineSpan {
    start: usize,
    end: usize,
    raw_end: usize,
}

#[derive(Debug, Clone)]
struct ParsedTable {
    lines: Vec<LineSpan>, // [0]=header, [1]=separator, [2..]=body
    aligns: Vec<TableAlign>,
    caret_row: usize,
    caret_col: usize,
    col_count: usize,
}

fn clamp_char_boundary(text: &str, idx: usize) -> usize {
    let mut i = idx.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn push_rep(out: &mut String, ch: char, count: usize) {
    for _ in 0..count {
        out.push(ch);
    }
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

/// Generates an aligned GFM Markdown table template, returning `(markdown, sel_start, sel_end)`
/// selecting `"Header 1"`.
pub fn insert_markdown_table(cols: usize, rows: usize) -> (String, usize, usize) {
    let cols = cols.clamp(1, 12);
    let rows = rows.clamp(1, 50);
    let mut header = Vec::with_capacity(cols);
    for c in 0..cols {
        let mut s = String::from("Header ");
        push_usize(&mut s, c + 1);
        header.push(s);
    }
    let mut data = Vec::with_capacity(rows + 1);
    data.push(header);
    for _ in 0..rows {
        data.push(vec![String::new(); cols]);
    }
    let aligns = vec![TableAlign::Left; cols];
    render_table(&data, &aligns, 0, 0)
}

/// Fast check for whether `caret_byte` lies inside an active (non-fenced) GFM Markdown table.
pub fn is_in_markdown_table(text: &str, caret_byte: usize) -> bool {
    parse_table_at(text, caret_byte).is_some()
}

/// Splits a pipe-table row into `(start_rel, end_rel)` byte ranges, ignoring `\|` and `` `...` ``.
fn split_row_cell_ranges(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut pipes: Vec<usize> = Vec::new();
    let mut i = 0usize;
    let mut in_code = false;
    while i < len {
        match bytes[i] {
            b'\\' if !in_code && i + 1 < len => {
                i += 2;
                continue;
            }
            b'`' => in_code = !in_code,
            b'|' if !in_code => pipes.push(i),
            _ => {}
        }
        i += 1;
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
        if let Some(&last_p) = pipes.last() {
            if last_p < trim_end {
                out.push((last_p + 1, trim_end));
            }
        }
    }
    out
}

fn parse_separator_row(line: &str) -> Option<Vec<TableAlign>> {
    let ranges = split_row_cell_ranges(line);
    if ranges.is_empty() || ranges.len() > MAX_TABLE_COLS {
        return None;
    }
    let mut aligns = Vec::with_capacity(ranges.len());
    for (s, e) in ranges {
        let cell = line.get(s..e)?.trim();
        let lc = cell.starts_with(':');
        let rc = cell.ends_with(':');
        let core = cell
            .strip_prefix(':')
            .unwrap_or(cell)
            .strip_suffix(':')
            .unwrap_or(cell);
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

fn looks_like_table_row(line: &str) -> bool {
    let t = line.trim();
    !t.is_empty() && t.contains('|') && !split_row_cell_ranges(line).is_empty()
}

fn collect_line_spans(text: &str) -> Vec<LineSpan> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            let end = if i > start && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            out.push(LineSpan {
                start,
                end,
                raw_end: i + 1,
            });
            start = i + 1;
        }
    }
    if start < bytes.len() || out.is_empty() {
        let end = if bytes.len() > start && bytes[bytes.len() - 1] == b'\r' {
            bytes.len() - 1
        } else {
            bytes.len()
        };
        out.push(LineSpan {
            start,
            end,
            raw_end: bytes.len(),
        });
    }
    out
}

fn is_line_inside_fence(text: &str, lines: &[LineSpan], target_line: usize) -> bool {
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
        if b.len() >= 3 && (b[0] == b'`' || b[0] == b'~') {
            let ch = b[0];
            let count = b.iter().take_while(|&&c| c == ch).count();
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

fn parse_table_at(text: &str, caret_byte: usize) -> Option<ParsedTable> {
    if text.is_empty() || text.len() > MAX_TABLE_EDIT_BYTES {
        return None;
    }
    let caret = clamp_char_boundary(text, caret_byte);
    let lines = collect_line_spans(text);
    let cur_idx = lines
        .iter()
        .position(|sp| caret >= sp.start && caret <= sp.end)
        .or_else(|| {
            lines
                .iter()
                .position(|sp| caret >= sp.start && caret < sp.raw_end)
        })?;
    if !looks_like_table_row(&text[lines[cur_idx].start..lines[cur_idx].end])
        || is_line_inside_fence(text, &lines, cur_idx)
    {
        return None;
    }
    let mut top = cur_idx;
    while top > 0
        && cur_idx - top < MAX_TABLE_ROWS
        && looks_like_table_row(&text[lines[top - 1].start..lines[top - 1].end])
    {
        top -= 1;
    }
    let mut bot = cur_idx;
    while bot + 1 < lines.len()
        && bot - top + 1 < MAX_TABLE_ROWS
        && looks_like_table_row(&text[lines[bot + 1].start..lines[bot + 1].end])
    {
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
        let mut row = Vec::with_capacity(tbl.col_count);
        for c in 0..tbl.col_count {
            let val = cells
                .get(c)
                .and_then(|&(s, e)| line.get(s..e))
                .map_or("", str::trim)
                .to_owned();
            row.push(val);
        }
        rows.push(row);
    }
    rows
}

fn render_table(
    rows: &[Vec<String>],
    aligns: &[TableAlign],
    target_row: usize,
    target_col: usize,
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
            out.push('\n');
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
            out.push_str("\n|");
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
    let (replacement, rs, re) = render_table(rows, aligns, target_row, target_col);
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
    let last_row = tbl.lines.len() - 1;
    let last_col = tbl.col_count.saturating_sub(1);
    if reverse {
        let (tr, tc) = if tbl.caret_row == 1 {
            (0, last_col)
        } else if tbl.caret_col > 0 {
            (tbl.caret_row, tbl.caret_col - 1)
        } else if tbl.caret_row == 0 {
            (0, 0)
        } else if tbl.caret_row == 2 {
            (0, last_col)
        } else {
            (tbl.caret_row - 1, last_col)
        };
        let (s, e) = existing_cell_selection(text, &tbl.lines[tr], tc);
        return Some(nav_only(s, e));
    }
    if tbl.caret_row == 1 && tbl.lines.len() > 2 {
        let (s, e) = existing_cell_selection(text, &tbl.lines[2], 0);
        return Some(nav_only(s, e));
    }
    if tbl.caret_row != 1 && tbl.caret_col < last_col {
        let (s, e) = existing_cell_selection(text, &tbl.lines[tbl.caret_row], tbl.caret_col + 1);
        return Some(nav_only(s, e));
    }
    if tbl.caret_row != 1 && tbl.caret_row < last_row {
        let nr = if tbl.caret_row == 0 {
            2
        } else {
            tbl.caret_row + 1
        };
        if nr < tbl.lines.len() && nr != 1 {
            let (s, e) = existing_cell_selection(text, &tbl.lines[nr], 0);
            return Some(nav_only(s, e));
        }
    }
    let mut rows = extract_rows(text, &tbl);
    rows.push(vec![String::new(); tbl.col_count]);
    let nr = rows.len() - 1;
    Some(build_replace_edit(&tbl, &rows, &tbl.aligns, nr, 0))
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

/// Pretty-formats the Markdown table under `caret_byte`, preserving alignments and cursor cell.
pub fn format_markdown_table(text: &str, caret_byte: usize) -> Option<TableEdit> {
    let tbl = parse_table_at(text, caret_byte)?;
    let rows = extract_rows(text, &tbl);
    let dr = tbl
        .caret_row
        .saturating_sub(usize::from(tbl.caret_row > 1))
        .min(rows.len().saturating_sub(1));
    Some(build_replace_edit(
        &tbl,
        &rows,
        &tbl.aligns,
        dr,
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
        let label = if r_idx == 0 {
            let mut s = String::from("Col ");
            push_usize(&mut s, ic + 1);
            s
        } else {
            String::new()
        };
        row.insert(ic, label);
    }
    let mut aligns = tbl.aligns.clone();
    aligns.resize(tbl.col_count, TableAlign::Left);
    aligns.insert(ic, TableAlign::Left);
    let dr = tbl
        .caret_row
        .saturating_sub(usize::from(tbl.caret_row > 1))
        .min(rows.len().saturating_sub(1));
    Some(build_replace_edit(&tbl, &rows, &aligns, dr, ic))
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
    let dr = tbl
        .caret_row
        .saturating_sub(usize::from(tbl.caret_row > 1))
        .min(rows.len().saturating_sub(1));
    Some(build_replace_edit(&tbl, &rows, &aligns, dr, tbl.caret_col))
}
