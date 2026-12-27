//! Lazy undo/redo bridge for Linux GTK 3 large files (> 256 KiB, <= 16 MiB) (#200).
//!
//! Keeps large files zero-copy on open (#150) by capturing the pre-edit baseline lazily on the
//! first GTK `insert-text` / `delete-range` signal (before default `G_SIGNAL_RUN_LAST` mutation)
//! and recording bounded post-edit snapshots up to `MAX_SINGLE_UNDO_BYTES` (16 MiB).

use std::ffi::{c_char, c_int};

use notezero::core::encoding::compute_stats;
use notezero::core::undo::{UndoStack, MAX_SINGLE_UNDO_BYTES};

use crate::linux::gtk_ffi::{GCallback, GPointer, GtkLib, GtkTextBuffer, GtkTextIter};
use crate::linux::large_file_gtk::{is_large_file, record_tab_undo_snapshot};
use crate::linux::LinuxApp;

/// Returns `true` when a large tab (> 256 KiB and <= 16 MiB) still has an unseeded lazy undo
/// stack and needs its pre-edit baseline captured before GTK mutates the buffer (#200).
pub(crate) fn needs_lazy_undo_seed(undo: &UndoStack, stats_bytes: usize) -> bool {
    undo.is_empty()
        && !undo.is_budget_exceeded()
        && is_large_file(stats_bytes)
        && stats_bytes <= MAX_SINGLE_UNDO_BYTES
}

/// Seeds `undo` with the pre-edit `before` text for a lazy-undo large tab, preserving its
/// clean/dirty saved marker so `Ctrl+Z` back to the initial state clears `dirty` (#200).
pub(crate) fn seed_lazy_undo_baseline(undo: &mut UndoStack, before: String, was_dirty: bool) {
    if !undo.is_empty() || undo.is_budget_exceeded() {
        return;
    }
    if before.len() > MAX_SINGLE_UNDO_BYTES {
        undo.mark_budget_exceeded();
        return;
    }
    let _ = undo.push(before);
    if was_dirty {
        undo.clear_saved();
    } else {
        undo.mark_saved();
    }
}

/// Records a post-edit snapshot for a large tab within `MAX_SINGLE_UNDO_BYTES` (16 MiB),
/// or marks `undo` budget-exceeded above 16 MiB without cloning the oversized buffer (#200).
pub(crate) fn record_large_typing_edit(
    undo: &mut UndoStack,
    est_bytes: usize,
    read_after: impl FnOnce() -> String,
) -> Option<usize> {
    if est_bytes > MAX_SINGLE_UNDO_BYTES || undo.is_budget_exceeded() {
        undo.mark_budget_exceeded();
        return None;
    }
    let after = read_after();
    let actual_len = after.len();
    if actual_len > MAX_SINGLE_UNDO_BYTES {
        undo.mark_budget_exceeded();
        return Some(actual_len);
    }
    record_tab_undo_snapshot(undo, &after);
    Some(actual_len)
}

/// Connects GTK 3 `insert-text` and `delete-range` pre-mutation signals (connect_flags=0,
/// running before default `G_SIGNAL_RUN_LAST` handlers) to lazily capture the initial undo
/// baseline for large files (> 256 KiB, <= 16 MiB) on first edit (#200).
pub(crate) unsafe fn connect_large_undo_signals(
    gtk: &GtkLib,
    src_buf: GtkTextBuffer,
    app_ptr: GPointer,
) {
    gtk.connect(
        src_buf,
        "insert-text",
        std::mem::transmute::<
            unsafe extern "C" fn(GPointer, *mut GtkTextIter, *const c_char, c_int, GPointer),
            GCallback,
        >(on_large_insert_text),
        app_ptr,
    );
    gtk.connect(
        src_buf,
        "delete-range",
        std::mem::transmute::<
            unsafe extern "C" fn(GPointer, *mut GtkTextIter, *mut GtkTextIter, GPointer),
            GCallback,
        >(on_large_delete_range),
        app_ptr,
    );
}

unsafe extern "C" fn on_large_insert_text(
    buf: GPointer,
    _location: *mut GtkTextIter,
    _text: *const c_char,
    _len: c_int,
    data: GPointer,
) {
    seed_large_undo_before_edit(buf, data);
}

unsafe extern "C" fn on_large_delete_range(
    buf: GPointer,
    _start: *mut GtkTextIter,
    _end: *mut GtkTextIter,
    data: GPointer,
) {
    seed_large_undo_before_edit(buf, data);
}

unsafe fn seed_large_undo_before_edit(buf: GPointer, data: GPointer) {
    if crate::linux::gtk_ffi::is_change_suppressed() || data.is_null() {
        return;
    }
    let app = &mut *(data as *mut LinuxApp);
    let Some(idx) = app
        .tabs
        .iter()
        .position(|t| (app.gtk.gtk_text_view_get_buffer)(t.src_view) == buf)
    else {
        return;
    };
    if !needs_lazy_undo_seed(&app.tabs[idx].undo, app.tabs[idx].stats.bytes) {
        return;
    }
    let before = app.gtk.read_buffer(buf);
    let was_dirty = app.tabs[idx].dirty;
    seed_lazy_undo_baseline(&mut app.tabs[idx].undo, before, was_dirty);
}

/// Computes whether a Linux tab is dirty after an edit, replace, or undo/redo transition,
/// preserving unsaved Encoding/EOL metadata changes (`meta_dirty`, #204).
pub(crate) fn compute_tab_dirty(undo: &UndoStack, meta_dirty: bool) -> bool {
    undo.is_dirty_with_meta(meta_dirty)
}

impl crate::linux::LinuxTab {
    /// Synchronizes `self.dirty` from the undo stack and `self.meta_dirty` via
    /// `compute_tab_dirty` so every edit/undo/redo/replace path shares one source of truth (Rule 140).
    pub(crate) fn sync_dirty(&mut self) {
        self.dirty = compute_tab_dirty(&self.undo, self.meta_dirty);
    }

    /// Clears both dirty flags (`dirty`, `meta_dirty`) atomically on Save, Save All,
    /// Auto-Save, Reload, and DiscardAndClose (Rule 142 symmetry with Win32 `TabState::clear_dirty`).
    pub(crate) fn clear_dirty(&mut self) {
        self.dirty = false;
        self.meta_dirty = false;
    }

    /// Marks the tab dirty due to an Encoding/EOL metadata change (`meta_dirty = true`, `dirty = true`),
    /// mirroring Win32 `TabState::mark_meta_dirty()` (Rule 143 4x2 lifecycle symmetry).
    pub(crate) fn mark_meta_dirty(&mut self) {
        self.meta_dirty = true;
        self.dirty = true;
    }
}

/// Applies an undone/redone snapshot to `app.tabs[idx]`, updates stats, reloads GTK buffer,
/// and releases `full_text` again when the restored text exceeds `LARGE_FILE_THRESHOLD` (#200).
pub(crate) unsafe fn finish_undo_redo_reload(app: &mut LinuxApp, idx: usize, restored: String) {
    let restored_bytes = restored.len();
    app.tabs[idx].fold.unfold_all();
    app.tabs[idx].multi_cursor.clear();
    if is_large_file(restored_bytes) {
        app.tabs[idx].stats.bytes = restored_bytes;
        app.tabs[idx].stats.chars = restored.chars().count();
    } else {
        app.tabs[idx].stats = compute_stats(&restored);
    }
    app.tabs[idx].full_text = restored;
    app.tabs[idx].sync_dirty();
    app.status_notice = None;
    crate::linux::fold_gutter_gtk::reload_projected_buffer(app, idx);
    if is_large_file(restored_bytes) {
        app.tabs[idx].full_text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::large_file_gtk::new_tab_undo_stack;

    #[test]
    fn issue_200_large_file_typing_supports_undo_redo_and_budget_notice() {
        // 1. Exact 324 KB repro (> 256 KiB LARGE_FILE_THRESHOLD, < 16 MiB MAX_SINGLE_UNDO_BYTES).
        let line = "line_00000_0123456789_abcdefghijklmnopqrstuvwxyz_0123\n";
        let initial = line.repeat(6_000);
        assert_eq!(initial.len(), 324_000);
        assert!(is_large_file(initial.len()) && initial.len() <= MAX_SINGLE_UNDO_BYTES);

        // Zero extra undo RAM on open (Issue #150 preserved).
        let mut undo = new_tab_undo_stack(&initial);
        assert!(undo.is_empty() && undo.total_bytes() == 0);
        assert!(needs_lazy_undo_seed(&undo, initial.len()));

        // First edit: pre-mutation signal seeds clean baseline, post-edit records typed text.
        seed_lazy_undo_baseline(&mut undo, initial.clone(), false);
        assert!(!needs_lazy_undo_seed(&undo, initial.len()));
        assert!(undo.is_at_saved());

        let after_x = format!("X{initial}");
        let after_xy = format!("XY{initial}");
        let after_xyz = format!("XYZ{initial}");
        assert_eq!(
            record_large_typing_edit(&mut undo, after_x.len(), || after_x.clone()),
            Some(after_x.len())
        );
        assert_eq!(
            record_large_typing_edit(&mut undo, after_xy.len(), || after_xy.clone()),
            Some(after_xy.len())
        );
        assert_eq!(
            record_large_typing_edit(&mut undo, after_xyz.len(), || after_xyz.clone()),
            Some(after_xyz.len())
        );
        assert!(!undo.is_at_saved() && !undo.is_budget_exceeded());

        // Multi-step Ctrl+Z unwinds back to clean initial state; Ctrl+Y redoes forward.
        assert_eq!(undo.undo(), Some(after_xy.as_str()));
        assert_eq!(undo.undo(), Some(after_x.as_str()));
        assert_eq!(undo.undo(), Some(initial.as_str()));
        assert!(undo.is_at_saved());
        assert_eq!(undo.undo(), None);
        assert_eq!(undo.redo(), Some(after_x.as_str()));
        assert!(!undo.is_at_saved());
        assert_eq!(undo.redo(), Some(after_xy.as_str()));
        assert_eq!(undo.redo(), Some(after_xyz.as_str()));

        // 2. Destructive Ctrl+A -> Delete on a 324 KB file must be undoable back to full text.
        let mut undo_del = new_tab_undo_stack(&initial);
        seed_lazy_undo_baseline(&mut undo_del, initial.clone(), false);
        assert_eq!(
            record_large_typing_edit(&mut undo_del, 0, String::new),
            Some(0)
        );
        assert!(!undo_del.is_at_saved());
        assert_eq!(undo_del.undo(), Some(initial.as_str()));
        assert!(undo_del.is_at_saved());

        // 3. Restored dirty draft preserves dirty state when undoing back to baseline.
        let mut undo_dirty = new_tab_undo_stack(&initial);
        seed_lazy_undo_baseline(&mut undo_dirty, initial.clone(), true);
        let _ = record_large_typing_edit(&mut undo_dirty, after_x.len(), || after_x.clone());
        assert_eq!(undo_dirty.undo(), Some(initial.as_str()));
        assert!(!undo_dirty.is_at_saved());

        // 4. Oversized (> 16 MiB) files skip cloning and set budget_exceeded so Ctrl+Z explains why.
        let mut undo_huge = UndoStack::new_empty();
        let over_cap = MAX_SINGLE_UNDO_BYTES + 64;
        assert!(!needs_lazy_undo_seed(&undo_huge, over_cap));
        let mut read_called = false;
        assert_eq!(
            record_large_typing_edit(&mut undo_huge, over_cap, || {
                read_called = true;
                String::new()
            }),
            None
        );
        assert!(!read_called, "must not read >16 MiB GTK buffer");
        assert!(undo_huge.is_budget_exceeded());
        assert_eq!(undo_huge.undo(), None);
    }

    #[test]
    fn issue_204_edit_undo_redo_and_replace_preserve_meta_dirty() {
        let initial = "foo123 alpha foo456\nline2 foo789\n";
        let mut undo = UndoStack::new(initial.to_owned());
        assert!(undo.is_at_saved());

        // 1. Exact Issue #204 repro: pending Encoding/EOL change (meta_dirty = true),
        // followed by identity Replace / Replace All ("alpha" -> "alpha") where text matches saved.
        let mut meta_dirty = true;
        undo.record_transition(initial, initial.to_owned());
        assert!(undo.is_at_saved());
        assert!(
            compute_tab_dirty(&undo, meta_dirty),
            "identity Replace/Replace All must keep dirty=true while meta_dirty=true"
        );

        // 2. Real edit + Undo back to saved text + Redo while meta_dirty = true.
        let edited = "foo123 BETA foo456\nline2 foo789\n";
        undo.record_transition(initial, edited.to_owned());
        assert!(!undo.is_at_saved());
        assert!(compute_tab_dirty(&undo, meta_dirty));

        assert_eq!(undo.undo(), Some(initial));
        assert!(undo.is_at_saved());
        assert!(
            compute_tab_dirty(&undo, meta_dirty),
            "Ctrl+Z back to saved text must keep dirty=true while meta_dirty=true"
        );

        assert_eq!(undo.redo(), Some(edited));
        assert!(!undo.is_at_saved());
        assert!(compute_tab_dirty(&undo, meta_dirty));

        // 3. After Save clears both undo saved index and meta_dirty, dirty clears cleanly.
        undo.mark_saved();
        meta_dirty = false;
        assert!(!compute_tab_dirty(&undo, meta_dirty));

        // 4. Clean tab (meta_dirty = false): edit -> dirty, undo back to saved -> clean.
        let edited2 = "foo123 GAMMA foo456\nline2 foo789\n";
        undo.record_transition(edited, edited2.to_owned());
        assert!(compute_tab_dirty(&undo, meta_dirty));
        assert_eq!(undo.undo(), Some(edited));
        assert!(!compute_tab_dirty(&undo, meta_dirty));
    }

    #[test]
    fn rule_139_large_file_undo_baseline_preserves_meta_dirty_on_undo() {
        let initial = "0123456789abcdef\n".repeat(18_000);
        assert!(is_large_file(initial.len()));
        let mut undo = new_tab_undo_stack(&initial);
        assert!(needs_lazy_undo_seed(&undo, initial.len()));

        // A large file with pending Encoding/EOL metadata (meta_dirty=true) and clean text
        // (dirty=false) seeds a clean text baseline (`was_dirty=false`) so Undo returns
        // `undo.is_at_saved() == true` while `compute_tab_dirty` keeps the tab dirty via meta_dirty.
        let mut meta_dirty = true;
        seed_lazy_undo_baseline(&mut undo, initial.clone(), false);
        let edited = format!("{initial}extra\n");
        undo.record_transition(&initial, edited);
        assert!(!undo.is_at_saved());
        assert!(compute_tab_dirty(&undo, meta_dirty));

        assert_eq!(undo.undo(), Some(initial.as_str()));
        assert!(undo.is_at_saved());
        assert!(compute_tab_dirty(&undo, meta_dirty));

        meta_dirty = false;
        assert!(!compute_tab_dirty(&undo, meta_dirty));
    }

    #[test]
    fn rule_142_linux_clear_dirty_symmetry_and_transitions() {
        use notezero::core::find_in_files::is_tab_unsaved;

        // Single-flag isolation: either dirty or meta_dirty alone marks a Linux tab unsaved.
        assert!(is_tab_unsaved(true, false, false));
        assert!(is_tab_unsaved(false, true, false));
        assert!(!is_tab_unsaved(false, false, false));

        let mut undo = UndoStack::new("initial".into());
        let mut meta_dirty = true;
        let mut dirty = compute_tab_dirty(&undo, meta_dirty);
        assert!(dirty);
        assert!(is_tab_unsaved(dirty, meta_dirty, false));

        // Edit + save + clear_dirty resets both flags and mark_saved aligns undo stack.
        assert!(undo.push("edited".into()));
        undo.mark_saved();
        (dirty, meta_dirty) = (false, false);
        assert!(!compute_tab_dirty(&undo, meta_dirty));
        assert!(!is_tab_unsaved(dirty, meta_dirty, false));

        // Undo past saved point re-dirties via compute_tab_dirty even with meta_dirty == false.
        assert_eq!(undo.undo(), Some("initial"));
        dirty = compute_tab_dirty(&undo, meta_dirty);
        assert!(dirty);
        assert!(is_tab_unsaved(dirty, meta_dirty, false));
    }
}
