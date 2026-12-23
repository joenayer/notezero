use notezero::core::code_fold::{detect_fold_regions, FoldRegion, FoldState};

use crate::win32::app::AppState;

/// Maximum document byte size for live gutter fold-region detection (keeps large-file scroll 60fps).
pub(crate) const MAX_GUTTER_FOLD_BYTES: usize = 256 * 1024;

/// Returns fold regions for the active tab (bounded for large files).
pub(crate) fn active_fold_regions(app: &AppState) -> Vec<FoldRegion> {
    let tab = app.tab();
    if tab.text.len() > MAX_GUTTER_FOLD_BYTES {
        return Vec::new();
    }
    detect_fold_regions(&tab.text, tab.path.as_deref())
}

/// Returns `"+"` if `line0` is a collapsed fold header, `"-"` if expanded, or `None`.
pub(crate) fn fold_marker_for_line(
    regions: &[FoldRegion],
    fold: &FoldState,
    line0: usize,
) -> Option<&'static str> {
    regions.iter().find(|r| r.start_line == line0).map(|_| {
        if fold.is_collapsed(line0) {
            "+"
        } else {
            "-"
        }
    })
}

/// Reconciles active tab collapsed fold indices after document edits (O(1) no-op when unfolded).
#[inline(never)]
pub(crate) fn reconcile_active_tab_folds(app: &mut AppState) {
    if app.tab().fold.is_empty() {
        return;
    }
    let regions = active_fold_regions(app);
    app.tab_mut().fold.reconcile_on_edit(&regions);
}

/// Toggles folding for the block at or enclosing the current caret line (`Ctrl+Alt+B`).
#[inline(never)]
pub(crate) fn toggle_fold_at_caret(app: &mut AppState) {
    app.sync_from_editor();
    let _ = app.poll_editor_caret();
    if app.tab().text.len() > MAX_GUTTER_FOLD_BYTES {
        app.notify_str("Code folding unavailable for files over 256 KB", true);
        return;
    }
    let line0 = app.tab().cursor_line.saturating_sub(1);
    let regions = detect_fold_regions(&app.tab().text, app.tab().path.as_deref());
    let toggled = app.tab_mut().fold.toggle_at(&regions, line0);
    let msg = match toggled {
        Some(true) => {
            let hidden = regions
                .iter()
                .rfind(|r| {
                    app.tab().fold.is_collapsed(r.start_line)
                        && r.start_line <= line0
                        && line0 <= r.end_line
                })
                .map_or(0, |r| r.end_line.saturating_sub(r.start_line));
            format!(
                "Folded {hidden} lines ({} region(s) folded)",
                app.tab().fold.collapsed_count()
            )
        }
        Some(false) => format!(
            "Expanded block ({} region(s) folded)",
            app.tab().fold.collapsed_count()
        ),
        None => "No foldable code block at current line".to_owned(),
    };
    app.notify_owned(msg, false);
}

/// Collapses all detected foldable regions in the active tab (`Alt+0`).
#[inline(never)]
pub(crate) fn fold_all_regions(app: &mut AppState) {
    app.sync_from_editor();
    if app.tab().text.len() > MAX_GUTTER_FOLD_BYTES {
        app.notify_str("Code folding unavailable for files over 256 KB", true);
        return;
    }
    let regions = detect_fold_regions(&app.tab().text, app.tab().path.as_deref());
    app.tab_mut().fold.fold_all(&regions);
    let count = app.tab().fold.collapsed_count();
    let msg = if count == 0 {
        "No foldable code regions detected".to_owned()
    } else {
        format!("Folded all {count} code region(s)")
    };
    app.notify_owned(msg, false);
}

/// Expands all collapsed code regions in the active tab (`Alt+Shift+0`).
#[inline(never)]
pub(crate) fn unfold_all_regions(app: &mut AppState) {
    app.tab_mut().fold.unfold_all();
    app.notify_str("Unfolded all code regions", false);
}
