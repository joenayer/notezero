//! Pure safe-Rust proportional split-view scroll synchronization math and re-entrancy guard.
//!
//! Maps Win32 `EDIT` first-visible-line coordinates and Reader View pixel scroll offsets onto
//! a shared `[0.0, 1.0]` scroll fraction while preventing bidirectional feedback loops or jitter.

/// Computes the normalized `[0.0, 1.0]` vertical scroll fraction of a line-based editor pane.
pub fn editor_scroll_ratio(first_visible_line: i32, line_count: i32, visible_lines: i32) -> f32 {
    let max_top = (line_count - visible_lines.max(1)).max(0);
    if max_top == 0 {
        return 0.0;
    }
    (first_visible_line.clamp(0, max_top) as f32) / (max_top as f32)
}

/// Computes the target Reader View pixel `scroll_y` for a normalized `[0.0, 1.0]` ratio.
pub fn reader_scroll_y_for_ratio(ratio: f32, content_height: i32, viewport_h: i32) -> i32 {
    let max_scroll = (content_height - viewport_h.max(1)).max(0);
    if max_scroll == 0 {
        return 0;
    }
    (ratio.clamp(0.0, 1.0) * (max_scroll as f32)).round() as i32
}

/// Computes the normalized `[0.0, 1.0]` vertical scroll fraction of the Reader View pane.
pub fn reader_scroll_ratio(scroll_y: i32, content_height: i32, viewport_h: i32) -> f32 {
    let max_scroll = (content_height - viewport_h.max(1)).max(0);
    if max_scroll == 0 {
        return 0.0;
    }
    (scroll_y.clamp(0, max_scroll) as f32) / (max_scroll as f32)
}

/// Computes the target Win32 `EDIT` 0-based first visible line for a normalized `[0.0, 1.0]` ratio.
pub fn editor_first_line_for_ratio(ratio: f32, line_count: i32, visible_lines: i32) -> i32 {
    let max_top = (line_count - visible_lines.max(1)).max(0);
    if max_top == 0 {
        return 0;
    }
    (ratio.clamp(0.0, 1.0) * (max_top as f32)).round() as i32
}

/// Re-entrancy and jitter guard for bidirectional split-pane scroll synchronization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SyncScrollGuard {
    locked: bool,
    last_editor_line: i32,
    last_reader_y: i32,
    last_ratio: f32,
}

impl Default for SyncScrollGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncScrollGuard {
    pub const fn new() -> Self {
        Self {
            locked: false,
            last_editor_line: -1,
            last_reader_y: -1,
            last_ratio: 0.0,
        }
    }

    /// Resets cached scroll anchors (e.g., on tab switch or document reload).
    pub fn reset(&mut self) {
        self.locked = false;
        self.last_editor_line = -1;
        self.last_reader_y = -1;
        self.last_ratio = 0.0;
    }

    /// Returns `true` if currently inside a programmatic scroll update.
    pub const fn is_locked(&self) -> bool {
        self.locked
    }

    /// Returns the most recently synchronized `[0.0, 1.0]` scroll fraction.
    pub const fn last_ratio(&self) -> f32 {
        self.last_ratio
    }

    /// Computes a new Reader View `scroll_y` when the editor pane moved to `first_visible_line`.
    /// Returns `None` if locked or if the editor line has not changed since the last sync.
    pub fn sync_from_editor(
        &mut self,
        first_visible_line: i32,
        line_count: i32,
        visible_lines: i32,
        content_height: i32,
        viewport_h: i32,
    ) -> Option<i32> {
        if self.locked || first_visible_line == self.last_editor_line {
            return None;
        }
        self.locked = true;
        let ratio = editor_scroll_ratio(first_visible_line, line_count, visible_lines);
        let target_y = reader_scroll_y_for_ratio(ratio, content_height, viewport_h);
        self.last_editor_line = first_visible_line;
        self.last_reader_y = target_y;
        self.last_ratio = ratio;
        self.locked = false;
        Some(target_y)
    }

    /// Computes a new editor `first_visible_line` when the Reader View moved to `scroll_y`.
    /// Returns `None` if locked or if `scroll_y` has not changed since the last sync.
    pub fn sync_from_reader(
        &mut self,
        scroll_y: i32,
        content_height: i32,
        viewport_h: i32,
        line_count: i32,
        visible_lines: i32,
    ) -> Option<i32> {
        if self.locked || scroll_y == self.last_reader_y {
            return None;
        }
        self.locked = true;
        let ratio = reader_scroll_ratio(scroll_y, content_height, viewport_h);
        let target_line = editor_first_line_for_ratio(ratio, line_count, visible_lines);
        self.last_reader_y = scroll_y;
        self.last_editor_line = target_line;
        self.last_ratio = ratio;
        self.locked = false;
        Some(target_line)
    }

    /// Records the actual editor line achieved after `EM_LINESCROLL` so clamping does not cause
    /// a reverse-direction bounce on the next timer tick.
    pub fn record_editor_line(&mut self, actual_first_line: i32) {
        self.last_editor_line = actual_first_line;
    }
}
