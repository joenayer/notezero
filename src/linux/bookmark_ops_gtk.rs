//! Linux GTK 3 Notepad++ Bookmark Bulk Operations parity (`core::bookmarks`):
//! - Invert Bookmarks (`IDM_BOOKMARK_INVERT`)
//! - Copy Bookmarked Lines (`IDM_BOOKMARK_COPY`)
//! - Cut Bookmarked Lines (`IDM_BOOKMARK_CUT`)
//! - Remove Bookmarked Lines (`IDM_BOOKMARK_DELETE`)
//! - Remove Unmarked Lines (`IDM_BOOKMARK_DELETE_UNBOOKMARKED`)

use notezero::core::bookmarks::{
    copy_bookmarked_lines, cut_bookmarked_lines, delete_bookmarked_lines,
    delete_unbookmarked_lines, BookmarkSet,
};

use crate::linux::reader_interactive::{
    copy_to_gtk_clipboard, record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::{fold_gutter_gtk, search_badge_gtk, session_io, source_highlight, LinuxApp};

/// Supported Notepad++-style bookmark bulk operations on Linux GTK 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BookmarkBulkOp {
    Invert,
    CopyBookmarked,
    CutBookmarked,
    DeleteBookmarked,
    DeleteUnbookmarked,
}

impl BookmarkBulkOp {
    /// Returns `true` when the operation modifies document text (blocked on read-only tabs).
    pub(crate) fn is_mutating(self) -> bool {
        matches!(
            self,
            Self::CutBookmarked | Self::DeleteBookmarked | Self::DeleteUnbookmarked
        )
    }
}

/// Pure-Rust outcome of executing a [`BookmarkBulkOp`] on document text + [`BookmarkSet`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BookmarkBulkOutcome {
    pub(crate) clipboard: Option<String>,
    pub(crate) new_text: Option<String>,
    pub(crate) bookmarks_changed: bool,
    pub(crate) notice: String,
}

fn line_noun(count: usize) -> &'static str {
    if count == 1 {
        "line"
    } else {
        "lines"
    }
}

fn count_in_range_bookmarks(text: &str, bookmarks: &BookmarkSet) -> (usize, usize) {
    if text.is_empty() {
        return (0, 0);
    }
    let mut total = 0usize;
    let mut matched = 0usize;
    for (idx, _) in text.split('\n').enumerate() {
        total += 1;
        if bookmarks.contains(idx) {
            matched += 1;
        }
    }
    (total, matched)
}

/// Prunes any stale bookmark indices `>= total_lines` so invert/count stays in-range.
fn prune_out_of_range_bookmarks(bookmarks: &mut BookmarkSet, total_lines: usize) -> bool {
    let before = bookmarks.lines();
    if before.iter().all(|&line| line < total_lines) {
        return false;
    }
    bookmarks.clear();
    for line in before {
        if line < total_lines {
            bookmarks.toggle(line);
        }
    }
    true
}

/// Executes a Notepad++ bookmark bulk operation purely against `text` and `bookmarks`.
/// Matches Win32 `core::bookmarks` line-splitting semantics (`split('\n')`).
pub(crate) fn apply_bookmark_bulk_op(
    text: &str,
    bookmarks: &mut BookmarkSet,
    op: BookmarkBulkOp,
) -> BookmarkBulkOutcome {
    let (total_lines, matched_lines) = count_in_range_bookmarks(text, bookmarks);
    match op {
        BookmarkBulkOp::Invert => {
            let pruned = prune_out_of_range_bookmarks(bookmarks, total_lines);
            if total_lines == 0 {
                return BookmarkBulkOutcome {
                    clipboard: None,
                    new_text: None,
                    bookmarks_changed: pruned,
                    notice: "No lines to bookmark".to_owned(),
                };
            }
            bookmarks.invert(total_lines);
            let n = bookmarks.len();
            BookmarkBulkOutcome {
                clipboard: None,
                new_text: None,
                bookmarks_changed: true,
                notice: format!("Inverted bookmarks ({n} bookmarked {})", line_noun(n)),
            }
        }
        BookmarkBulkOp::CopyBookmarked => {
            if matched_lines == 0 {
                return BookmarkBulkOutcome {
                    clipboard: None,
                    new_text: None,
                    bookmarks_changed: false,
                    notice: "No bookmarked lines to copy".to_owned(),
                };
            }
            let copied = copy_bookmarked_lines(text, bookmarks);
            BookmarkBulkOutcome {
                clipboard: Some(copied),
                new_text: None,
                bookmarks_changed: false,
                notice: format!(
                    "Copied {matched_lines} bookmarked {}",
                    line_noun(matched_lines)
                ),
            }
        }
        BookmarkBulkOp::CutBookmarked => {
            if matched_lines == 0 {
                return BookmarkBulkOutcome {
                    clipboard: None,
                    new_text: None,
                    bookmarks_changed: false,
                    notice: "No bookmarked lines to cut".to_owned(),
                };
            }
            let (copied, remaining) = cut_bookmarked_lines(text, bookmarks);
            BookmarkBulkOutcome {
                clipboard: Some(copied),
                new_text: Some(remaining),
                bookmarks_changed: true,
                notice: format!(
                    "Cut {matched_lines} bookmarked {}",
                    line_noun(matched_lines)
                ),
            }
        }
        BookmarkBulkOp::DeleteBookmarked => {
            if matched_lines == 0 {
                return BookmarkBulkOutcome {
                    clipboard: None,
                    new_text: None,
                    bookmarks_changed: false,
                    notice: "No bookmarked lines to remove".to_owned(),
                };
            }
            let remaining = delete_bookmarked_lines(text, bookmarks);
            BookmarkBulkOutcome {
                clipboard: None,
                new_text: Some(remaining),
                bookmarks_changed: true,
                notice: format!(
                    "Removed {matched_lines} bookmarked {}",
                    line_noun(matched_lines)
                ),
            }
        }
        BookmarkBulkOp::DeleteUnbookmarked => {
            if matched_lines == 0 {
                return BookmarkBulkOutcome {
                    clipboard: None,
                    new_text: None,
                    bookmarks_changed: false,
                    notice: "No bookmarked lines — keeping document unchanged".to_owned(),
                };
            }
            let removed = total_lines.saturating_sub(matched_lines);
            if removed == 0 {
                return BookmarkBulkOutcome {
                    clipboard: None,
                    new_text: None,
                    bookmarks_changed: false,
                    notice: "All lines are already bookmarked".to_owned(),
                };
            }
            let remaining = delete_unbookmarked_lines(text, bookmarks);
            BookmarkBulkOutcome {
                clipboard: None,
                new_text: Some(remaining),
                bookmarks_changed: true,
                notice: format!("Removed {removed} unmarked {}", line_noun(removed)),
            }
        }
    }
}

/// Maps recordable Linux bookmark bulk operations to their Win32-parity `MacroStep` (#210).
pub(crate) fn macro_step_for_bookmark_op(
    op: BookmarkBulkOp,
) -> Option<notezero::core::macros::MacroStep> {
    use notezero::core::macros::MacroStep;
    match op {
        BookmarkBulkOp::DeleteBookmarked => Some(MacroStep::DeleteBookmarkedLines),
        BookmarkBulkOp::DeleteUnbookmarked => Some(MacroStep::DeleteUnbookmarkedLines),
        BookmarkBulkOp::Invert | BookmarkBulkOp::CopyBookmarked | BookmarkBulkOp::CutBookmarked => {
            None
        }
    }
}

/// Runs a Notepad++ bookmark bulk operation on the active Linux GTK 3 tab.
///
/// Note on undo semantics: `core::undo::UndoStack` snapshots document text only (matching
/// Win32 `IDM_BOOKMARK_CUT` / `DELETE` / `DELETE_UNBOOKMARKED`), so Ctrl+Z restores the
/// deleted text while leaving bookmark markers as-is.
pub(crate) unsafe fn run_bookmark_op_active(app: &mut LinuxApp, op: BookmarkBulkOp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if op.is_mutating() && reject_if_read_only(app, idx) {
        return;
    }

    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let mut next_bookmarks = app.tabs[idx].bookmarks.clone();
    let outcome = apply_bookmark_bulk_op(&old_text, &mut next_bookmarks, op);

    if let Some(ref clip_text) = outcome.clipboard {
        if !copy_to_gtk_clipboard(app, clip_text) {
            set_status_notice(app, "Clipboard unavailable — nothing changed");
            return;
        }
    }

    if outcome.bookmarks_changed {
        app.tabs[idx].bookmarks = next_bookmarks;
    }

    if let Some(new_text) = outcome.new_text {
        app.tabs[idx].full_text = new_text.clone();
        app.tabs[idx].fold.unfold_all();
        fold_gutter_gtk::reload_projected_buffer(app, idx);
        source_highlight::refresh_tab_syntax(app, idx);
        record_undo_transition(&mut app.tabs[idx], &old_text, &new_text);
        if let Some(step) = macro_step_for_bookmark_op(op) {
            crate::linux::macros_gtk::record_macro_step(app, step);
        }
        app.last_find_char_offset = None;
        app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
        app.refresh_reader_and_status(idx);
        session_io::mark_session_dirty(app);
        if app.find_visible {
            search_badge_gtk::refresh_find_badge_for_tab(app, idx);
        }
        fold_gutter_gtk::queue_gutter_redraw(app, idx);
    } else if outcome.bookmarks_changed {
        session_io::mark_session_dirty(app);
        fold_gutter_gtk::queue_gutter_redraw(app, idx);
    }

    set_status_notice(app, &outcome.notice);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::palette_gtk::{filter_linux_palette_commands, LinuxCommandId};

    #[test]
    fn linux_bookmark_bulk_ops_invert_copy_cut_and_delete_parity() {
        let doc = "alpha\nbeta\ngamma\ndelta";

        // 0. is_mutating() classifies read-only-safe vs text-mutating ops accurately.
        assert!(!BookmarkBulkOp::Invert.is_mutating());
        assert!(!BookmarkBulkOp::CopyBookmarked.is_mutating());
        assert!(BookmarkBulkOp::CutBookmarked.is_mutating());
        assert!(BookmarkBulkOp::DeleteBookmarked.is_mutating());
        assert!(BookmarkBulkOp::DeleteUnbookmarked.is_mutating());

        // 1. Invert bookmarks on non-empty, stale out-of-range, and empty docs.
        let mut bm = BookmarkSet::default();
        bm.toggle(1);
        bm.toggle(99); // stale out-of-range index must be pruned before inverting
        let inv = apply_bookmark_bulk_op(doc, &mut bm, BookmarkBulkOp::Invert);
        assert_eq!(bm.lines(), vec![0, 2, 3]);
        assert!(inv.bookmarks_changed);
        assert_eq!(inv.new_text, None);
        assert_eq!(inv.notice, "Inverted bookmarks (3 bookmarked lines)");

        let mut empty_bm = BookmarkSet::default();
        empty_bm.toggle(5);
        let inv_empty = apply_bookmark_bulk_op("", &mut empty_bm, BookmarkBulkOp::Invert);
        assert!(empty_bm.is_empty());
        assert!(inv_empty.bookmarks_changed);
        assert_eq!(inv_empty.notice, "No lines to bookmark");

        // 2. Copy bookmarked lines (non-mutating, ignores stale out-of-range lines, 0-bookmark no-op).
        let mut zero_bm = BookmarkSet::default();
        let cp_none = apply_bookmark_bulk_op(doc, &mut zero_bm, BookmarkBulkOp::CopyBookmarked);
        assert_eq!(cp_none.clipboard, None);
        assert_eq!(cp_none.notice, "No bookmarked lines to copy");

        let mut copy_bm = BookmarkSet::default();
        copy_bm.toggle(0);
        copy_bm.toggle(2);
        copy_bm.toggle(99);
        let cp = apply_bookmark_bulk_op(doc, &mut copy_bm, BookmarkBulkOp::CopyBookmarked);
        assert_eq!(cp.clipboard.as_deref(), Some("alpha\ngamma"));
        assert_eq!(cp.new_text, None);
        assert!(!cp.bookmarks_changed);
        assert_eq!(cp.notice, "Copied 2 bookmarked lines");

        // 3. Cut bookmarked lines copies & removes marked lines and clears bookmarks.
        let mut cut_bm = BookmarkSet::default();
        cut_bm.toggle(1);
        let cut = apply_bookmark_bulk_op(doc, &mut cut_bm, BookmarkBulkOp::CutBookmarked);
        assert_eq!(cut.clipboard.as_deref(), Some("beta"));
        assert_eq!(cut.new_text.as_deref(), Some("alpha\ngamma\ndelta"));
        assert!(cut_bm.is_empty());
        assert!(cut.bookmarks_changed);
        assert_eq!(cut.notice, "Cut 1 bookmarked line");

        // 4. Delete bookmarked lines removes marked lines without clipboard overwrite (including CRLF).
        let mut del_bm = BookmarkSet::default();
        del_bm.toggle(0);
        del_bm.toggle(3);
        let del = apply_bookmark_bulk_op(
            "a\r\nb\r\nc\r\nd",
            &mut del_bm,
            BookmarkBulkOp::DeleteBookmarked,
        );
        assert_eq!(del.clipboard, None);
        assert_eq!(del.new_text.as_deref(), Some("b\r\nc\r"));
        assert!(del_bm.is_empty());
        assert_eq!(del.notice, "Removed 2 bookmarked lines");

        // 5. Delete unbookmarked lines: refuses wipe at 0 bookmarks, no-ops when all bookmarked, else keeps marked.
        let mut none_bm = BookmarkSet::default();
        let no_wipe = apply_bookmark_bulk_op(doc, &mut none_bm, BookmarkBulkOp::DeleteUnbookmarked);
        assert_eq!(no_wipe.new_text, None);
        assert_eq!(
            no_wipe.notice,
            "No bookmarked lines — keeping document unchanged"
        );

        let mut all_bm = BookmarkSet::default();
        all_bm.toggle(0);
        let all_res = apply_bookmark_bulk_op(
            "only-one-line",
            &mut all_bm,
            BookmarkBulkOp::DeleteUnbookmarked,
        );
        assert_eq!(all_res.new_text, None);
        assert!(!all_res.bookmarks_changed);
        assert_eq!(all_res.notice, "All lines are already bookmarked");

        let mut keep_bm = BookmarkSet::default();
        keep_bm.toggle(1);
        keep_bm.toggle(3);
        let kept = apply_bookmark_bulk_op(doc, &mut keep_bm, BookmarkBulkOp::DeleteUnbookmarked);
        assert_eq!(kept.new_text.as_deref(), Some("beta\ndelta"));
        assert_eq!(keep_bm.lines(), vec![0, 1]);
        assert!(kept.bookmarks_changed);
        assert_eq!(kept.notice, "Removed 2 unmarked lines");

        // 6. Command Palette fuzzy discovery ranks all 5 bookmark bulk commands #1.
        for (q, expected) in [
            ("invert bookmarks", LinuxCommandId::InvertBookmarks),
            ("copy bookmarked", LinuxCommandId::CopyBookmarkedLines),
            ("cut bookmarked", LinuxCommandId::CutBookmarkedLines),
            ("remove bookmarked", LinuxCommandId::DeleteBookmarkedLines),
            ("remove unmarked", LinuxCommandId::DeleteUnbookmarkedLines),
        ] {
            assert_eq!(
                filter_linux_palette_commands(q).first().map(|c| c.id),
                Some(expected),
                "palette query {q:?}"
            );
        }
    }
}
