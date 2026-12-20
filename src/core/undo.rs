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
        }
        self.total_bytes = self.total_bytes.saturating_add(text.len());
        self.snapshots.push(text);
        while self.snapshots.len() > self.max_levels
            || (self.snapshots.len() > 2 && self.total_bytes > self.max_bytes)
        {
            let removed = self.snapshots.remove(0);
            self.total_bytes = self.total_bytes.saturating_sub(removed.len());
        }
        self.index = self.snapshots.len() - 1;
        self.skipped_large = false;
        true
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
            self.skipped_large = true;
        } else {
            self.total_bytes = text.len();
            self.snapshots.push(text);
            self.skipped_large = false;
        }
    }
}
