//! Notepad++-parity Line Bookmarks (`Ctrl+F2` / `F2` / `Shift+F2`).
//!
//! Stores 0-based logical line numbers in a sorted `Vec<usize>` with wrap-around
//! navigation, line-delta shifting, bookmark inversion, and cut/copy/delete bookmarked
//! (or unbookmarked) line transforms.

/// Sorted set of 0-based bookmarked logical lines for a single document tab.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookmarkSet {
    lines: Vec<usize>,
}

impl BookmarkSet {
    /// Toggles bookmark on `line` (0-based). Returns `true` if now bookmarked.
    pub fn toggle(&mut self, line: usize) -> bool {
        match self.lines.binary_search(&line) {
            Ok(pos) => {
                self.lines.remove(pos);
                false
            }
            Err(pos) => {
                self.lines.insert(pos, line);
                true
            }
        }
    }

    pub fn contains(&self, line: usize) -> bool {
        self.lines.binary_search(&line).is_ok()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Returns all bookmarked 0-based line indices in ascending order.
    pub fn lines(&self) -> Vec<usize> {
        self.lines.clone()
    }

    /// Next bookmarked line strictly after `current_line`, wrapping to the first bookmark.
    pub fn next_after(&self, current_line: usize) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        let target = current_line.saturating_add(1);
        let pos = self.lines.partition_point(|&l| l < target);
        self.lines.get(pos).or_else(|| self.lines.first()).copied()
    }

    /// Previous bookmarked line strictly before `current_line`, wrapping to the last bookmark.
    pub fn prev_before(&self, current_line: usize) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        let pos = self.lines.partition_point(|&l| l < current_line);
        if pos > 0 {
            self.lines.get(pos - 1).copied()
        } else {
            self.lines.last().copied()
        }
    }

    /// Inverts bookmarks across `0..total_lines`.
    pub fn invert(&mut self, total_lines: usize) {
        let mut next = Vec::with_capacity(total_lines.saturating_sub(self.lines.len()));
        for line in 0..total_lines {
            if !self.contains(line) {
                next.push(line);
            }
        }
        self.lines = next;
    }

    /// Shifts bookmarks after `delta_lines` lines were inserted (`> 0`) or deleted (`< 0`)
    /// starting at `(edit_line, edit_col)` (both 0-based).
    pub fn adjust_for_line_delta(&mut self, edit_line: usize, edit_col: usize, delta_lines: isize) {
        if delta_lines == 0 || self.lines.is_empty() {
            return;
        }
        let mut updated = Vec::with_capacity(self.lines.len());
        if delta_lines > 0 {
            let add = delta_lines as usize;
            let pivot = if edit_col == 0 {
                edit_line
            } else {
                edit_line.saturating_add(1)
            };
            for &line in &self.lines {
                if line >= pivot {
                    updated.push(line.saturating_add(add));
                } else {
                    updated.push(line);
                }
            }
        } else {
            let removed = delta_lines.unsigned_abs();
            let del_start = edit_line.saturating_add(1);
            let del_end = edit_line.saturating_add(removed);
            for &line in &self.lines {
                if line < del_start {
                    updated.push(line);
                } else if line > del_end {
                    updated.push(line.saturating_sub(removed));
                }
            }
        }
        updated.dedup();
        self.lines = updated;
    }
}

/// Copies all bookmarked lines (joined with `\n`) in ascending line order.
pub fn copy_bookmarked_lines(text: &str, bookmarks: &BookmarkSet) -> String {
    if bookmarks.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (idx, line) in text.split('\n').enumerate() {
        if bookmarks.contains(idx) {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
        }
    }
    out
}

/// Cuts all bookmarked lines, returning `(copied_text, remaining_text)` and clearing `bookmarks`.
pub fn cut_bookmarked_lines(text: &str, bookmarks: &mut BookmarkSet) -> (String, String) {
    let copied = copy_bookmarked_lines(text, bookmarks);
    let remaining = delete_bookmarked_lines(text, bookmarks);
    (copied, remaining)
}

/// Removes every bookmarked line from `text` and clears `bookmarks`.
pub fn delete_bookmarked_lines(text: &str, bookmarks: &mut BookmarkSet) -> String {
    if bookmarks.is_empty() {
        return text.to_owned();
    }
    let mut remaining = Vec::new();
    for (idx, line) in text.split('\n').enumerate() {
        if !bookmarks.contains(idx) {
            remaining.push(line);
        }
    }
    bookmarks.clear();
    remaining.join("\n")
}

/// Removes every *unbookmarked* line from `text`, keeping only bookmarked lines and
/// re-indexing `bookmarks` to `0..kept_count`.
pub fn delete_unbookmarked_lines(text: &str, bookmarks: &mut BookmarkSet) -> String {
    let mut kept = Vec::new();
    for (idx, line) in text.split('\n').enumerate() {
        if bookmarks.contains(idx) {
            kept.push(line);
        }
    }
    bookmarks.clear();
    for idx in 0..kept.len() {
        bookmarks.toggle(idx);
    }
    kept.join("\n")
}
