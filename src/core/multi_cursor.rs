//! Multi-Cursor & Column Block Editing core engine (`Alt+Shift+Arrows` / `Ctrl+Alt+Click`).
//!
//! Pure-Rust, zero-dependency, UTF-8-safe multi-caret editing and rectangular column
//! selection copy/paste with zero panics and zero `unsafe`.

/// Upper bound on lines in a single rectangular column selection to prevent OOM caret allocation.
pub const MAX_COLUMN_RECT_LINES: usize = 100_000;

/// 0-based `(line, col)` caret position where `col` is a Unicode scalar (`char`) index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Caret {
    pub line: usize,
    pub col: usize,
}

/// Normalized inclusive line range and half-open char-column range `[left_col, right_col)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ColumnRect {
    pub top_line: usize,
    pub bottom_line: usize,
    pub left_col: usize,
    pub right_col: usize,
}

/// Multi-cursor & rectangular column selection state for a document tab.
#[derive(Debug, Clone, Default)]
pub struct MultiCursorState {
    carets: Vec<Caret>,
    column_rect: Option<ColumnRect>,
}

impl MultiCursorState {
    pub fn from_caret(c: Caret) -> Self {
        Self {
            carets: vec![c],
            column_rect: None,
        }
    }

    pub fn carets(&self) -> &[Caret] {
        &self.carets
    }

    pub fn caret_count(&self) -> usize {
        self.carets.len()
    }

    pub fn is_multi(&self) -> bool {
        self.carets.len() > 1 || self.column_rect.is_some()
    }

    pub fn column_rect(&self) -> Option<ColumnRect> {
        self.column_rect
    }

    pub fn set_primary(&mut self, c: Caret) {
        self.carets.clear();
        self.carets.push(c);
        self.column_rect = None;
    }

    /// Collapses back to the first caret (or `(0, 0)` if empty).
    pub fn clear(&mut self) {
        let first = self.carets.first().copied().unwrap_or_default();
        self.carets.clear();
        self.carets.push(first);
        self.column_rect = None;
    }

    /// Toggles a caret at `c` (used by `Ctrl+Alt+Click`), keeping at least 1 caret.
    pub fn toggle_caret(&mut self, c: Caret) {
        if let Some(pos) = self.carets.iter().position(|&x| x == c) {
            if self.carets.len() > 1 {
                self.carets.remove(pos);
            }
        } else {
            self.carets.push(c);
            crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
            self.carets.dedup();
        }
        self.column_rect = None;
    }

    /// Adds a caret one line below the lowest caret at the same visual column (`Alt+Shift+Down`).
    pub fn add_caret_below(&mut self, text: &str) -> bool {
        let lines = split_lines_keep_empty(text);
        if lines.is_empty() {
            return false;
        }
        let anchor = self.carets.last().copied().unwrap_or_default();
        let next_line = anchor.line.saturating_add(1);
        if next_line >= lines.len() {
            return false;
        }
        let next = Caret {
            line: next_line,
            col: anchor.col,
        };
        if !self.carets.contains(&next) {
            self.carets.push(next);
            crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
        }
        self.column_rect = None;
        true
    }

    /// Adds a caret one line above the highest caret at the same visual column (`Alt+Shift+Up`).
    pub fn add_caret_above(&mut self, text: &str) -> bool {
        let lines = split_lines_keep_empty(text);
        if lines.is_empty() {
            return false;
        }
        let anchor = self.carets.first().copied().unwrap_or_default();
        if anchor.line == 0 {
            return false;
        }
        let prev = Caret {
            line: anchor.line - 1,
            col: anchor.col,
        };
        if !self.carets.contains(&prev) {
            self.carets.push(prev);
            crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
        }
        self.column_rect = None;
        true
    }

    /// Sets an explicit rectangular column selection spanning `[l1..=l2]` and `[c1..c2)`.
    /// Clamps the line span to `MAX_COLUMN_RECT_LINES` to prevent unbounded caret allocation.
    pub fn set_column_rect(&mut self, l1: usize, c1: usize, l2: usize, c2: usize) {
        let top_line = l1.min(l2);
        let bottom_line = l1
            .max(l2)
            .min(top_line.saturating_add(MAX_COLUMN_RECT_LINES - 1));
        let left_col = c1.min(c2);
        let right_col = c1.max(c2);
        self.column_rect = Some(ColumnRect {
            top_line,
            bottom_line,
            left_col,
            right_col,
        });
        self.carets.clear();
        for line in top_line..=bottom_line {
            self.carets.push(Caret {
                line,
                col: left_col,
            });
        }
    }

    /// Inserts `insert` simultaneously at every active caret (clamping columns to line lengths)
    /// and advances each caret's column by `insert.chars().count()`.
    pub fn apply_insert(&mut self, text: &str, insert: &str) -> String {
        if self.carets.is_empty() || insert.is_empty() {
            return text.to_owned();
        }
        let mut lines: Vec<String> = split_lines_keep_empty(text)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let insert_chars = insert.chars().count();

        // Process in reverse order so earlier carets on the same line never shift later offsets.
        crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
        self.carets.dedup();
        let mut updated = self.carets.clone();
        for idx in (0..updated.len()).rev() {
            let c = updated[idx];
            if let Some(line_str) = lines.get_mut(c.line) {
                let char_len = line_str.chars().count();
                let col = c.col.min(char_len);
                let byte_idx = char_to_byte(line_str, col);
                line_str.insert_str(byte_idx, insert);
                updated[idx] = Caret {
                    line: c.line,
                    col: col.saturating_add(insert_chars),
                };
            }
        }
        self.carets = updated;
        lines.join("\n")
    }

    /// Deletes 1 character immediately before every active caret simultaneously.
    pub fn apply_backspace(&mut self, text: &str) -> String {
        if self.carets.is_empty() {
            return text.to_owned();
        }
        let mut lines: Vec<String> = split_lines_keep_empty(text)
            .into_iter()
            .map(str::to_owned)
            .collect();
        crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
        self.carets.dedup();
        let mut updated = self.carets.clone();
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
                }
            }
        }
        self.carets = updated;
        lines.join("\n")
    }

    /// Copies the rectangular column block (or the line slice at each active caret) joined by `\n`.
    pub fn copy_column_block(&self, text: &str) -> String {
        let lines = split_lines_keep_empty(text);
        if let Some(rect) = self.column_rect {
            let mut out = Vec::new();
            for line_idx in rect.top_line..=rect.bottom_line {
                let slice = lines
                    .get(line_idx)
                    .map(|l| char_slice(l, rect.left_col, rect.right_col))
                    .unwrap_or("");
                out.push(slice);
            }
            return out.join("\n");
        }
        let mut out = Vec::new();
        for c in &self.carets {
            if let Some(line) = lines.get(c.line) {
                let start_b = char_to_byte(line, c.col);
                out.push(&line[start_b..]);
            }
        }
        out.join("\n")
    }

    /// Pastes a rectangular column block (row-by-row if multi-line, or replicated across all
    /// rows if single-line) into the active column rect or across all active carets.
    pub fn paste_column_block(&mut self, text: &str, block_text: &str) -> String {
        let mut lines: Vec<String> = split_lines_keep_empty(text)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let paste_rows: Vec<&str> = block_text
            .split('\n')
            .map(|r| r.trim_end_matches('\r'))
            .collect();
        if paste_rows.is_empty() {
            return text.to_owned();
        }
        let single_row = paste_rows.len() == 1;

        if let Some(rect) = self.column_rect {
            for (row_offset, line_idx) in (rect.top_line..=rect.bottom_line).enumerate() {
                if let Some(line_str) = lines.get_mut(line_idx) {
                    let piece = if single_row {
                        paste_rows[0]
                    } else {
                        paste_rows.get(row_offset).copied().unwrap_or("")
                    };
                    let len_chars = line_str.chars().count();
                    let l_col = rect.left_col.min(len_chars);
                    let r_col = rect.right_col.min(len_chars).max(l_col);
                    let sb = char_to_byte(line_str, l_col);
                    let eb = char_to_byte(line_str, r_col);
                    line_str.replace_range(sb..eb, piece);
                }
            }
            return lines.join("\n");
        }

        // Paste across active carets
        crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
        self.carets.dedup();
        for idx in (0..self.carets.len()).rev() {
            let c = self.carets[idx];
            if let Some(line_str) = lines.get_mut(c.line) {
                let piece = if single_row {
                    paste_rows[0]
                } else {
                    paste_rows.get(idx).copied().unwrap_or("")
                };
                let col = c.col.min(line_str.chars().count());
                let sb = char_to_byte(line_str, col);
                line_str.insert_str(sb, piece);
                self.carets[idx].col = col.saturating_add(piece.chars().count());
            }
        }
        lines.join("\n")
    }
}

fn split_lines_keep_empty(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return vec![""];
    }
    text.split('\n').map(|l| l.trim_end_matches('\r')).collect()
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn char_slice(s: &str, start_col: usize, end_col: usize) -> &str {
    let sb = char_to_byte(s, start_col);
    let eb = char_to_byte(s, end_col.max(start_col));
    &s[sb..eb]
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
