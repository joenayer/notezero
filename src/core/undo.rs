//! Multi-level Undo/Redo snapshot stack (128 levels, deduplicated, 32 MiB byte-budgeted).

const MAX_UNDO_LEVELS: usize = 128;

/// Maximum total RAM retained across all snapshots in one tab's undo stack (32 MiB).
pub const MAX_UNDO_BUDGET_BYTES: usize = 32 * 1024 * 1024;

/// Maximum size of a single undo snapshot (16 MiB) so at least one full before/after pair
/// always fits within `MAX_UNDO_BUDGET_BYTES`.
pub const MAX_SINGLE_UNDO_BYTES: usize = MAX_UNDO_BUDGET_BYTES / 2;

/// Bounded, deduplicated, byte-budgeted text snapshot stack supporting multi-level undo and redo.
#[derive(Debug, Clone)]
pub struct UndoStack {
    snapshots: Vec<String>,
    index: usize,
    saved_index: Option<usize>,
    max_levels: usize,
    max_bytes: usize,
    total_bytes: usize,
    skipped_large: bool,
}

impl UndoStack {
    /// Creates a new stack seeded with `initial` text (or marked budget-exceeded if `initial`
    /// exceeds `MAX_SINGLE_UNDO_BYTES`).
    pub fn new(initial: String) -> Self {
        Self::with_budget(initial, MAX_UNDO_LEVELS, MAX_UNDO_BUDGET_BYTES)
    }

    /// Creates an empty stack with zero retained snapshots (used for lazy-seeded large files
    /// to avoid duplicating multi-megabyte buffers in RAM on open).
    pub fn new_empty() -> Self {
        Self {
            snapshots: Vec::new(),
            index: 0,
            saved_index: Some(0),
            max_levels: MAX_UNDO_LEVELS,
            max_bytes: MAX_UNDO_BUDGET_BYTES,
            total_bytes: 0,
            skipped_large: false,
        }
    }

    /// Creates a new stack with a custom maximum history depth (at least 2).
    pub fn with_capacity(initial: String, max_levels: usize) -> Self {
        Self::with_budget(initial, max_levels, MAX_UNDO_BUDGET_BYTES)
    }

    /// Creates a new stack with custom depth and byte-budget limits.
    pub fn with_budget(initial: String, max_levels: usize, max_bytes: usize) -> Self {
        let limit = max_bytes.max(2);
        if initial.len() > limit / 2 {
            return Self {
                snapshots: Vec::new(),
                index: 0,
                saved_index: None,
                max_levels: max_levels.max(2),
                max_bytes: limit,
                total_bytes: 0,
                skipped_large: true,
            };
        }
        let bytes = initial.len();
        Self {
            snapshots: vec![initial],
            index: 0,
            saved_index: Some(0),
            max_levels: max_levels.max(2),
            max_bytes: limit,
            total_bytes: bytes,
            skipped_large: false,
        }
    }

    /// Pushes a new snapshot if it differs from the current snapshot, clearing any redo tail
    /// and evicting the oldest snapshots once `max_levels` or `max_bytes` is exceeded.
    /// Returns `false` and marks `is_budget_exceeded()` if `text` exceeds `max_bytes / 2`.
    pub fn push(&mut self, text: String) -> bool {
        if text.len() > self.max_bytes / 2 {
            self.skipped_large = true;
            return false;
        }
        if self
            .snapshots
            .get(self.index)
            .is_some_and(|cur| *cur == text)
        {
            self.skipped_large = false;
            return true;
        }
        if !self.snapshots.is_empty() && self.index + 1 < self.snapshots.len() {
            for dropped in self.snapshots.drain(self.index + 1..) {
                self.total_bytes = self.total_bytes.saturating_sub(dropped.len());
            }
            if self.saved_index.is_some_and(|s| s > self.index) {
                self.saved_index = None;
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(text.len());
        self.snapshots.push(text);
        while self.snapshots.len() > self.max_levels
            || (self.snapshots.len() > 2 && self.total_bytes > self.max_bytes)
        {
            let removed = self.snapshots.remove(0);
            self.total_bytes = self.total_bytes.saturating_sub(removed.len());
            self.saved_index = match self.saved_index {
                Some(0) | None => None,
                Some(s) => Some(s - 1),
            };
        }
        self.index = self.snapshots.len() - 1;
        self.skipped_large = false;
        true
    }

    /// Pushes `text` as a new snapshot, or—when `coalesce` is `true` and we are at a non-saved
    /// tip (`index > 0`, no redo tail, `saved_index != Some(index)`)—replaces the current tip in
    /// place so consecutive multi-caret edits undo/redo in a single step.
    pub fn push_coalesced(&mut self, text: String, coalesce: bool) -> bool {
        if !coalesce
            || self.index == 0
            || self.index + 1 != self.snapshots.len()
            || self.saved_index == Some(self.index)
        {
            return self.push(text);
        }
        if text.len() > self.max_bytes / 2 {
            self.skipped_large = true;
            return false;
        }
        if self
            .snapshots
            .get(self.index - 1)
            .is_some_and(|prev| *prev == text)
        {
            if let Some(dropped) = self.snapshots.pop() {
                self.total_bytes = self.total_bytes.saturating_sub(dropped.len());
            }
            self.index -= 1;
            self.skipped_large = false;
            return true;
        }
        if let Some(cur) = self.snapshots.get_mut(self.index) {
            if *cur == text {
                self.skipped_large = false;
                return true;
            }
            self.total_bytes = self
                .total_bytes
                .saturating_sub(cur.len())
                .saturating_add(text.len());
            *cur = text;
        }
        while self.snapshots.len() > 2 && self.total_bytes > self.max_bytes {
            let removed = self.snapshots.remove(0);
            self.total_bytes = self.total_bytes.saturating_sub(removed.len());
            self.saved_index = match self.saved_index {
                Some(0) | None => None,
                Some(s) => Some(s - 1),
            };
        }
        self.index = self.snapshots.len().saturating_sub(1);
        self.skipped_large = false;
        true
    }

    /// Marks the current snapshot as matching the last saved state on disk.
    pub fn mark_saved(&mut self) {
        self.saved_index = Some(self.index);
    }

    /// Clears the saved-state marker (e.g. when restoring an unsaved dirty draft).
    pub fn clear_saved(&mut self) {
        self.saved_index = None;
    }

    /// Marks the undo stack as exceeding the single-snapshot byte budget (> 16 MiB)
    /// without allocating a copy of the oversized text, clearing the saved marker.
    pub fn mark_budget_exceeded(&mut self) {
        self.saved_index = None;
        self.skipped_large = true;
    }

    /// Returns `true` when the active snapshot matches the last saved state on disk.
    pub fn is_at_saved(&self) -> bool {
        self.saved_index
            .is_some_and(|s| s == self.index && !self.snapshots.is_empty())
    }

    /// Records a `before -> after` transition, lazily seeding `before` when the stack is empty
    /// (so large files stay zero-copy on open until the first mutation).
    pub fn record_transition(&mut self, before: &str, after: String) -> bool {
        if before.len() > self.max_bytes / 2 || after.len() > self.max_bytes / 2 {
            self.skipped_large = true;
            return false;
        }
        if self.snapshots.is_empty() && !self.push(before.to_owned()) {
            return false;
        }
        self.push(after)
    }

    /// Steps backward one snapshot and returns it, if available.
    pub fn undo(&mut self) -> Option<&str> {
        if self.index == 0 {
            return None;
        }
        self.index -= 1;
        self.snapshots.get(self.index).map(String::as_str)
    }

    /// Steps forward one snapshot and returns it, if available.
    pub fn redo(&mut self) -> Option<&str> {
        if self.index + 1 >= self.snapshots.len() {
            return None;
        }
        self.index += 1;
        self.snapshots.get(self.index).map(String::as_str)
    }

    pub fn can_undo(&self) -> bool {
        self.index > 0
    }

    pub fn can_redo(&self) -> bool {
        self.index + 1 < self.snapshots.len()
    }

    pub fn is_budget_exceeded(&self) -> bool {
        self.skipped_large
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn current(&self) -> &str {
        self.snapshots.get(self.index).map_or("", String::as_str)
    }

    pub fn len(&self) -> usize {
        self.snapshots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }

    /// Resets the stack to a single initial snapshot (or empty/budget-exceeded if oversized).
    pub fn reset(&mut self, text: String) {
        self.snapshots.clear();
        self.total_bytes = 0;
        self.index = 0;
        if text.len() > self.max_bytes / 2 {
            self.saved_index = None;
            self.skipped_large = true;
        } else {
            self.total_bytes = text.len();
            self.snapshots.push(text);
            self.saved_index = Some(0);
            self.skipped_large = false;
        }
    }

    /// Returns `true` when either the text differs from the last saved snapshot or an unsaved
    /// metadata change (Encoding / Line Ending conversion) is pending (`meta_dirty`).
    #[inline]
    pub fn is_dirty_with_meta(&self, meta_dirty: bool) -> bool {
        !self.is_at_saved() || meta_dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_stack_tracks_saved_state_across_undo_redo_and_save() {
        let mut s = UndoStack::new("orig".into());
        assert!(s.is_at_saved());
        assert!(s.push("origZ".into()));
        assert!(!s.is_at_saved());
        assert_eq!(s.undo(), Some("orig"));
        assert!(s.is_at_saved());
        assert_eq!(s.redo(), Some("origZ"));
        assert!(!s.is_at_saved());

        s.mark_saved();
        assert!(s.is_at_saved());
        assert_eq!(s.undo(), Some("orig"));
        assert!(!s.is_at_saved());
        assert_eq!(s.redo(), Some("origZ"));
        assert!(s.is_at_saved());

        // Diverging after undo clears saved_index when saved state was on discarded redo branch.
        assert_eq!(s.undo(), Some("orig"));
        assert!(s.push("branch".into()));
        assert!(!s.is_at_saved());
        assert_eq!(s.undo(), Some("orig"));
        assert!(!s.is_at_saved());

        s.clear_saved();
        assert!(!s.is_at_saved());

        // Lazy-seeded large-file stack also tracks saved state on first transition.
        let mut lazy = UndoStack::new_empty();
        assert!(lazy.record_transition("large-orig", "large-edit".into()));
        assert!(!lazy.is_at_saved());
        assert_eq!(lazy.undo(), Some("large-orig"));
        assert!(lazy.is_at_saved());
    }

    #[test]
    fn rule_133_meta_dirty_preserved_across_undo_redo_and_cleared_on_save_or_autosave() {
        let mut s = UndoStack::new("alpha\nbeta\n".into());
        // Clean baseline at saved snapshot, then metadata-only dirty without any text edit.
        assert!(!s.is_dirty_with_meta(false));
        let mut meta_dirty = true; // Encoding/EOL changed on disk-backed tab
        assert!(s.is_dirty_with_meta(meta_dirty));

        // Edit + Undo back to saved text must remain dirty while meta_dirty is true.
        assert!(s.push("alpha\nbeta!\n".into()));
        assert!(s.is_dirty_with_meta(meta_dirty));
        assert_eq!(s.undo(), Some("alpha\nbeta\n"));
        assert!(s.is_at_saved());
        assert!(
            s.is_dirty_with_meta(meta_dirty),
            "Undo back to saved text must stay dirty while Encoding/EOL meta_dirty is true"
        );

        // Redo stays dirty; Save / Auto-Save marks undo saved and clears meta_dirty.
        assert_eq!(s.redo(), Some("alpha\nbeta!\n"));
        assert!(s.is_dirty_with_meta(meta_dirty));
        s.mark_saved();
        meta_dirty = false;
        assert!(!s.is_dirty_with_meta(meta_dirty));

        // Undo after Auto-Save / Save becomes dirty; Redo back to saved snapshot clears dirty.
        assert_eq!(s.undo(), Some("alpha\nbeta\n"));
        assert!(s.is_dirty_with_meta(meta_dirty));
        assert_eq!(s.redo(), Some("alpha\nbeta!\n"));
        assert!(!s.is_dirty_with_meta(meta_dirty));
    }

    #[test]
    fn rule_141_win32_sync_and_clear_dirty_parity_transitions() {
        use crate::core::find_in_files::is_tab_unsaved;

        let mut undo = UndoStack::new("initial".into());
        let (mut meta_dirty, mut editor_dirty) = (true, true);
        // sync_dirty parity: meta_dirty keeps dirty=true even at saved undo snapshot.
        let mut dirty = undo.is_dirty_with_meta(meta_dirty);
        assert!(dirty);
        assert!(is_tab_unsaved(dirty, meta_dirty, editor_dirty));

        // Edit + save + undo-past-save flips dirty back to true even when meta_dirty=false.
        assert!(undo.push("edited".into()));
        undo.mark_saved();
        // clear_dirty parity: resets all 3 dirty flags atomically.
        (dirty, meta_dirty, editor_dirty) = (false, false, false);
        assert!(!is_tab_unsaved(dirty, meta_dirty, editor_dirty));
        assert_eq!(undo.undo(), Some("initial"));
        dirty = undo.is_dirty_with_meta(meta_dirty);
        assert!(dirty);
        assert!(is_tab_unsaved(dirty, meta_dirty, editor_dirty));
    }

    #[test]
    fn rule_143_mark_meta_dirty_4x2_lifecycle_parity() {
        use crate::core::find_in_files::is_tab_unsaved;

        let mut undo = UndoStack::new("line1\n".into());
        // 1. Clean baseline.
        let (mut dirty, mut meta_dirty, mut editor_dirty) = (false, false, false);
        assert!(!is_tab_unsaved(dirty, meta_dirty, editor_dirty));
        assert!(!undo.is_dirty_with_meta(meta_dirty));

        // 2. mark_meta_dirty() sets both meta_dirty and dirty on Encoding/EOL change.
        (meta_dirty, dirty) = (true, true);
        assert!(is_tab_unsaved(dirty, meta_dirty, editor_dirty));
        assert!(undo.is_dirty_with_meta(meta_dirty));

        // 3. Edit + Undo back to saved text: sync_dirty() keeps dirty=true while meta_dirty=true.
        assert!(undo.push("line1\nline2\n".into()));
        assert_eq!(undo.undo(), Some("line1\n"));
        assert!(undo.is_at_saved());
        dirty = undo.is_dirty_with_meta(meta_dirty);
        assert!(dirty);
        assert!(is_tab_unsaved(dirty, meta_dirty, editor_dirty));

        // 4. Save + clear_dirty() resets all flags and aligns undo saved marker.
        undo.mark_saved();
        (dirty, meta_dirty, editor_dirty) = (false, false, false);
        assert!(!undo.is_dirty_with_meta(meta_dirty));
        assert!(!is_tab_unsaved(dirty, meta_dirty, editor_dirty));
    }
}
