//! Multi-Cursor & Column Block Editing core engine (`Alt+Shift+Arrows` / `Ctrl+Alt+Click`).
//!
//! Pure-Rust, zero-dependency, UTF-8-safe multi-caret editing and rectangular column
//! selection copy/paste with zero panics and zero `unsafe`.

pub use crate::core::multi_cursor_ops::{
    byte_offset_to_caret, caret_to_byte_offset, word_at_caret, MAX_MULTI_CARETS,
};

/// Upper bound on lines in a single rectangular column selection to prevent OOM caret allocation.
pub const MAX_COLUMN_RECT_LINES: usize = 100_000;

/// Coalescing category for grouped single-step multi-caret undo/redo bursts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McEditKind {
    Insert,
    Backspace,
    Delete,
}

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
    column_anchor_col: Option<usize>,
    column_active_col: Option<usize>,
    undo_edit_kind: Option<McEditKind>,
}

impl MultiCursorState {
    pub fn from_caret(c: Caret) -> Self {
        Self {
            carets: vec![c],
            column_rect: None,
            column_anchor_col: None,
            column_active_col: None,
            undo_edit_kind: None,
        }
    }

    /// Starts or continues a grouped multi-caret undo burst. Returns `true` when `kind` matches
    /// the immediately preceding multi-caret edit so `UndoStack::push_coalesced` can fold it into
    /// a single undo step; passing `None` breaks the group.
    pub fn begin_undo_step(&mut self, kind: Option<McEditKind>) -> bool {
        let coalesce = kind.is_some() && self.undo_edit_kind == kind;
        self.undo_edit_kind = kind;
        coalesce
    }

    /// Breaks any active grouped multi-caret undo burst.
    pub fn reset_undo_group(&mut self) {
        self.undo_edit_kind = None;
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

    fn clear_rect(&mut self) {
        self.column_rect = None;
        self.column_anchor_col = None;
        self.column_active_col = None;
    }

    pub fn set_primary(&mut self, c: Caret) {
        self.carets.clear();
        self.carets.push(c);
        self.clear_rect();
        self.reset_undo_group();
    }

    /// Collapses back to the first caret (or `(0, 0)` if empty).
    pub fn clear(&mut self) {
        let first = self.carets.first().copied().unwrap_or_default();
        self.carets.clear();
        self.carets.push(first);
        self.clear_rect();
        self.reset_undo_group();
    }

    /// Compact status-bar indicator when multi-cursor or column selection is active.
    pub fn status_summary(&self) -> Option<String> {
        if let Some(r) = self.column_rect {
            let rows = r.bottom_line.saturating_sub(r.top_line).saturating_add(1);
            let cols = r.right_col.saturating_sub(r.left_col);
            if cols > 0 {
                return Some(format!("{rows}x{cols} col"));
            }
        }
        if self.carets.len() > 1 {
            return Some(format!("{} carets", self.carets.len()));
        }
        None
    }

    /// Extends or shrinks a rectangular column selection horizontally (`Alt+Shift+Right/Left`).
    pub fn extend_column_horizontal(&mut self, delta: isize) {
        let Some(first) = self.carets.first().copied() else {
            return;
        };
        let last = self.carets.last().copied().unwrap_or(first);
        let (top, bottom) = match self.column_rect {
            Some(r) => (r.top_line, r.bottom_line),
            None => (first.line.min(last.line), first.line.max(last.line)),
        };
        let anchor = self.column_anchor_col.unwrap_or(first.col);
        let cur = self.column_active_col.unwrap_or(anchor);
        let next = if delta >= 0 {
            cur.saturating_add(delta as usize)
        } else {
            cur.saturating_sub(delta.unsigned_abs())
        };
        let left = anchor.min(next);
        let right = anchor.max(next);
        self.set_column_rect(top, left, bottom, right);
        self.column_anchor_col = Some(anchor);
        self.column_active_col = Some(next);
        self.reset_undo_group();
        for c in &mut self.carets {
            c.col = next;
        }
    }

    /// Moves every active caret horizontally by `delta` characters (clamped to each line's bounds).
    pub fn move_carets_horizontal(&mut self, text: &str, delta: isize) {
        let lines = split_lines_keep_empty(text);
        for c in &mut self.carets {
            let max_col = lines.get(c.line).map_or(0, |l| l.chars().count());
            c.col = if delta >= 0 {
                c.col.saturating_add(delta as usize).min(max_col)
            } else {
                c.col.saturating_sub(delta.unsigned_abs()).min(max_col)
            };
        }
        crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
        self.carets.dedup();
        self.clear_rect();
        self.reset_undo_group();
    }

    /// Places carets at the end of every non-overlapping occurrence of `query` in `text`
    /// (`Alt+F3` / Select All Occurrences), capped at `MAX_MULTI_CARETS`. Returns the number of
    /// occurrences matched (`0` leaves existing carets unchanged).
    pub fn select_all_occurrences(&mut self, text: &str, query: &str) -> usize {
        let found = crate::core::multi_cursor_ops::find_all_occurrence_carets(text, query);
        if found.is_empty() {
            return 0;
        }
        let count = found.len();
        self.carets = found;
        self.clear_rect();
        self.reset_undo_group();
        count
    }

    /// Finds the next occurrence of `query` after the last caret (wrapping once) and adds a caret
    /// at its end (`Ctrl+D` semantics). Returns `true` if a new caret was added.
    pub fn add_next_occurrence(&mut self, text: &str, query: &str) -> bool {
        if query.is_empty() || text.is_empty() {
            return false;
        }
        let anchor = self.carets.last().copied().unwrap_or_default();
        let start_byte = caret_to_byte_offset(text, anchor).min(text.len());
        let mut search_pos = start_byte;
        for pass in 0..2 {
            let end_limit = if pass == 0 { text.len() } else { start_byte };
            while search_pos < end_limit {
                let Some(rel) = text[search_pos..end_limit].find(query) else {
                    break;
                };
                let end_byte = search_pos + rel + query.len();
                let candidate = byte_offset_to_caret(text, end_byte);
                if !self.carets.contains(&candidate) {
                    self.carets.push(candidate);
                    crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
                    self.clear_rect();
                    self.reset_undo_group();
                    return true;
                }
                search_pos = end_byte;
            }
            search_pos = 0;
        }
        false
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
        self.clear_rect();
        self.reset_undo_group();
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
        self.clear_rect();
        self.reset_undo_group();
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
        self.clear_rect();
        self.reset_undo_group();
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
        self.reset_undo_group();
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
                for later in &mut updated[(idx + 1)..] {
                    if later.line == c.line {
                        later.col = later.col.saturating_add(insert_chars);
                    } else {
                        break;
                    }
                }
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
        self.carets = updated;
        lines.join("\n")
    }

    /// Forward-deletes 1 character immediately after every active caret within its line
    /// (matching `apply_backspace`'s single-line, LF-normalized internal buffer contract).
    pub fn apply_delete(&mut self, text: &str) -> String {
        if self.carets.is_empty() {
            return text.to_owned();
        }
        let mut lines: Vec<String> = split_lines_keep_empty(text)
            .into_iter()
            .map(str::to_owned)
            .collect();
        crate::core::compact_sort_by(&mut self.carets, |a, b| a.cmp(b));
        self.carets.dedup();
        for idx in (0..self.carets.len()).rev() {
            let c = self.carets[idx];
            if let Some(line_str) = lines.get_mut(c.line) {
                let char_len = line_str.chars().count();
                if c.col < char_len {
                    let sb = char_to_byte(line_str, c.col);
                    let eb = char_to_byte(line_str, c.col + 1);
                    line_str.replace_range(sb..eb, "");
                    for later in &mut self.carets[(idx + 1)..] {
                        if later.line == c.line {
                            later.col = later.col.saturating_sub(1);
                        } else {
                            break;
                        }
                    }
                }
            }
        }
        self.carets.dedup();
        lines.join("\n")
    }

    /// Replaces the active non-empty `column_rect` on every spanned line with `insert` and
    /// collapses to vertical carets, or falls back to `apply_insert`.
    pub fn apply_replace_or_insert(&mut self, text: &str, insert: &str) -> String {
        if let Some(rect) = self.column_rect.filter(|r| r.left_col < r.right_col) {
            let out = self.replace_column_rect(text, rect, insert);
            let new_col = rect.left_col.saturating_add(insert.chars().count());
            self.collapse_rect_to_carets(&out, rect.top_line, rect.bottom_line, new_col);
            return out;
        }
        self.clear_rect();
        self.apply_insert(text, insert)
    }

    /// Deletes the active non-empty `column_rect` (if any), or runs `apply_backspace`.
    pub fn apply_backspace_or_rect(&mut self, text: &str) -> String {
        if let Some(rect) = self.column_rect.filter(|r| r.left_col < r.right_col) {
            let out = self.replace_column_rect(text, rect, "");
            self.collapse_rect_to_carets(&out, rect.top_line, rect.bottom_line, rect.left_col);
            return out;
        }
        self.clear_rect();
        self.apply_backspace(text)
    }

    /// Deletes the active non-empty `column_rect` (if any), or runs `apply_delete`.
    pub fn apply_delete_or_rect(&mut self, text: &str) -> String {
        if let Some(rect) = self.column_rect.filter(|r| r.left_col < r.right_col) {
            let out = self.replace_column_rect(text, rect, "");
            self.collapse_rect_to_carets(&out, rect.top_line, rect.bottom_line, rect.left_col);
            return out;
        }
        self.clear_rect();
        self.apply_delete(text)
    }

    fn replace_column_rect(&self, text: &str, rect: ColumnRect, replacement: &str) -> String {
        let mut lines: Vec<String> = split_lines_keep_empty(text)
            .into_iter()
            .map(str::to_owned)
            .collect();
        for line_idx in rect.top_line..=rect.bottom_line {
            if let Some(line_str) = lines.get_mut(line_idx) {
                let len_chars = line_str.chars().count();
                let l_col = rect.left_col.min(len_chars);
                let r_col = rect.right_col.min(len_chars).max(l_col);
                let sb = char_to_byte(line_str, l_col);
                let eb = char_to_byte(line_str, r_col);
                line_str.replace_range(sb..eb, replacement);
            }
        }
        lines.join("\n")
    }

    fn collapse_rect_to_carets(&mut self, text: &str, top: usize, bottom: usize, col: usize) {
        self.clear_rect();
        self.carets.clear();
        let lines = split_lines_keep_empty(text);
        let max_line = lines.len().saturating_sub(1);
        let clamped_top = top.min(max_line);
        let clamped_bottom = bottom.min(max_line);
        for line in clamped_top..=clamped_bottom {
            let max_col = lines.get(line).map_or(0, |l| l.chars().count());
            self.carets.push(Caret {
                line,
                col: col.min(max_col),
            });
        }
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
        self.undo_edit_kind = None;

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

pub(crate) fn split_lines_keep_empty(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return vec![""];
    }
    text.split('\n').map(|l| l.trim_end_matches('\r')).collect()
}

pub(crate) fn char_to_byte(s: &str, char_idx: usize) -> usize {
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

/// Bounded column-edit entrypoint used by MCP `notezero_column_edit` (#90).
pub fn run_column_edit_checked(
    text: &str,
    op: &str,
    rect: ColumnRect,
    value: &str,
    max_output_bytes: usize,
) -> Result<String, String> {
    crate::core::multi_cursor_ops::run_column_edit_checked(text, op, rect, value, max_output_bytes)
}
