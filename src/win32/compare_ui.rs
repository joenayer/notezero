//! Win32 UI integration for Split-View Two-Document Compare & Clone to Other View.

use notezero::core::settings::ReaderMode;
use notezero::core::split_compare::{
    build_clone_document, build_two_doc_compare_document, SecondaryPaneMode,
};

use crate::win32::app::{AppState, StatusNotice};

/// Starts Split-View Two-Document Compare between the active tab and the next open tab.
pub(crate) fn start_compare_tabs(app: &mut AppState) {
    if app.tabs.len() < 2 {
        app.status_notice = Some(StatusNotice::warn(
            "Open at least 2 tabs to compare side-by-side",
        ));
        app.invalidate();
        return;
    }
    app.sync_from_editor();
    let right_idx = (app.active + 1) % app.tabs.len();
    app.parity.compare.start_compare(right_idx);
    app.settings.sync_scroll = true;
    app.set_reader_mode(ReaderMode::Split);
    refresh_secondary_pane(app);
    let left_title = app.tabs[app.active].title.clone();
    let right_title = app.tabs[right_idx].title.clone();
    let hunk_count = app.parity.compare.hunks.len();
    app.status_notice = Some(StatusNotice::info(format!(
        "Comparing '{left_title}' ↔ '{right_title}' ({hunk_count} hunk(s)) — Alt+F7 next, Ctrl+Alt+X exit"
    )));
    app.refresh_menus();
    app.invalidate();
}

/// Clones the active tab into the right Split pane for independent scrolling/reference.
pub(crate) fn start_clone_other_view(app: &mut AppState) {
    app.sync_from_editor();
    app.parity.compare.start_clone();
    app.set_reader_mode(ReaderMode::Split);
    refresh_secondary_pane(app);
    let title = app.tab().title.clone();
    app.status_notice = Some(StatusNotice::info(format!(
        "Cloned '{title}' to right Split pane (Ctrl+Alt+X to exit)"
    )));
    app.refresh_menus();
    app.invalidate();
}

/// Exits Split-View Compare or Clone back to normal view.
pub(crate) fn exit_compare_or_clone(app: &mut AppState) {
    if !app.parity.compare.is_active() {
        return;
    }
    app.parity.compare.exit();
    app.status_notice = Some(StatusNotice::info("Exited Split Compare / Clone view"));
    app.refresh_menus();
    app.invalidate();
}

/// Navigates to the next or previous diff hunk in Split-View Compare mode.
pub(crate) fn jump_diff_hunk(app: &mut AppState, forward: bool) {
    if !matches!(
        app.parity.compare.mode,
        SecondaryPaneMode::CompareTab { .. }
    ) {
        app.status_notice = Some(StatusNotice::warn(
            "Start Split Compare (Ctrl+Alt+D) to jump between differences",
        ));
        app.invalidate();
        return;
    }
    refresh_secondary_pane(app);
    let cur = app.tab().cursor_line;
    let target = if forward {
        app.parity.compare.next_hunk_line(cur)
    } else {
        app.parity.compare.prev_hunk_line(cur)
    };
    if let Some(line) = target {
        app.jump_to_source_line(line);
        app.status_notice = Some(StatusNotice::info(format!("Diff hunk at line {line}")));
    } else {
        app.status_notice = Some(StatusNotice::info("Files are identical — no diff hunks"));
    }
    app.invalidate();
}

/// Lazily refreshes the cached Compare or Clone `Document` whenever either tab's `doc_gen` changes.
pub(crate) fn refresh_secondary_pane(app: &mut AppState) {
    match app.parity.compare.mode {
        SecondaryPaneMode::Off => {}
        SecondaryPaneMode::CompareTab { right_tab } => {
            if right_tab >= app.tabs.len() || right_tab == app.active {
                app.parity.compare.exit();
                return;
            }
            let left_gen = app.tabs[app.active].doc_gen;
            let right_gen = app.tabs[right_tab].doc_gen;
            if app.parity.compare.cached_doc.is_some()
                && app.parity.compare.cached_left_gen == left_gen
                && app.parity.compare.cached_right_gen == right_gen
            {
                return;
            }
            let (doc, _summary, hunks) = build_two_doc_compare_document(
                &app.tabs[app.active].title,
                &app.tabs[app.active].text,
                &app.tabs[right_tab].title,
                &app.tabs[right_tab].text,
            );
            app.parity.compare.cached_left_gen = left_gen;
            app.parity.compare.cached_right_gen = right_gen;
            app.parity.compare.set_hunks(hunks);
            app.parity.compare.cached_doc = Some(doc);
            app.tabs[app.active].reader.invalidate_layout();
        }
        SecondaryPaneMode::CloneActive => {
            let left_gen = app.tabs[app.active].doc_gen;
            if app.parity.compare.cached_doc.is_some()
                && app.parity.compare.cached_left_gen == left_gen
            {
                return;
            }
            let doc = build_clone_document(&app.tabs[app.active].title, &app.tabs[app.active].text);
            app.parity.compare.cached_left_gen = left_gen;
            app.parity.compare.cached_doc = Some(doc);
            app.tabs[app.active].reader.invalidate_layout();
        }
    }
}
