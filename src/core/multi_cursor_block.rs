//! Column-block copy/paste and rectangular selection helpers for [`MultiCursorState`].

use crate::core::multi_cursor::{char_to_byte, split_lines_keep_empty, Caret, MultiCursorState};

fn char_slice(s: &str, start_col: usize, end_col: usize) -> &str {
    let sb = char_to_byte(s, start_col);
    let eb = char_to_byte(s, end_col.max(start_col));
    &s[sb..eb]
}

impl MultiCursorState {
    pub(crate) fn collapse_rect_to_carets(
        &mut self,
        text: &str,
        top: usize,
        bottom: usize,
        col: usize,
    ) {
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
        self.clear_spans();
        self.reset_undo_group();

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
                let piece_chars = piece.chars().count();
                self.carets[idx].col = col.saturating_add(piece_chars);
                for later in &mut self.carets[(idx + 1)..] {
                    if later.line == c.line {
                        later.col = later.col.saturating_add(piece_chars);
                    } else {
                        break;
                    }
                }
            }
        }
        lines.join("\n")
    }
}
