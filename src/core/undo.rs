//! Multi-level Undo/Redo snapshot stack (128 levels, deduplicated).

const MAX_UNDO_LEVELS: usize = 128;

/// Bounded, deduplicated text snapshot stack supporting multi-level undo and redo.
#[derive(Debug, Clone)]
pub struct UndoStack {
    snapshots: Vec<String>,
    index: usize,
    max_levels: usize,
}

impl UndoStack {
    /// Creates a new stack seeded with `initial` text.
    pub fn new(initial: String) -> Self {
        Self::with_capacity(initial, MAX_UNDO_LEVELS)
    }

    /// Creates an empty stack with zero retained snapshots (used for large files to avoid
    /// duplicating multi-megabyte buffers in RAM).
    pub fn new_empty() -> Self {
        Self {
            snapshots: Vec::new(),
            index: 0,
            max_levels: MAX_UNDO_LEVELS,
        }
    }

    /// Creates a new stack with a custom maximum history depth (at least 2).
    pub fn with_capacity(initial: String, max_levels: usize) -> Self {
        Self {
            snapshots: vec![initial],
            index: 0,
            max_levels: max_levels.max(2),
        }
    }

    /// Pushes a new snapshot if it differs from the current snapshot, clearing any redo tail.
    pub fn push(&mut self, text: String) {
        if self
            .snapshots
            .get(self.index)
            .is_some_and(|cur| *cur == text)
        {
            return;
        }
        self.snapshots.truncate(self.index + 1);
        self.snapshots.push(text);
        if self.snapshots.len() > self.max_levels {
            let overflow = self.snapshots.len() - self.max_levels;
            self.snapshots.drain(0..overflow);
        }
        self.index = self.snapshots.len() - 1;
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

    pub fn current(&self) -> &str {
        self.snapshots.get(self.index).map_or("", String::as_str)
    }

    pub fn len(&self) -> usize {
        self.snapshots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }

    /// Resets the stack to a single initial snapshot.
    pub fn reset(&mut self, text: String) {
        self.snapshots.clear();
        self.snapshots.push(text);
        self.index = 0;
    }
}
