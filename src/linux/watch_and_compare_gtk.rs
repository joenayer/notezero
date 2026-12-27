//! Linux GTK 3 External File-Change Watcher and Split-View Two-Document Compare / Clone View.
use std::ffi::c_int;

use notezero::core::diff_engine::DiffSummary;
use notezero::core::encoding::{decode_bytes, decode_bytes_with, Encoding, LineEnding};
use notezero::core::file_watch::{
    evaluate_external_change, reset_undo_for_reload, ExternalChangeAction, FileStamp,
};
use notezero::core::find_in_files::is_tab_unsaved;
use notezero::core::reader::detect_format;
use notezero::core::reader_cache::IncrementalReaderCache;
use notezero::core::settings::ReaderMode;
use notezero::core::split_compare::{
    build_clone_document, build_two_doc_compare_document, SecondaryPaneMode, SplitCompareSession,
};

use crate::linux::gtk_ffi::{cstr, GPointer};
use crate::linux::large_file_gtk::is_large_file;
use crate::linux::outline_and_bookmarks_gtk::{
    current_cursor_line_0based, jump_active_tab_to_line, outline_entry_target_line_0based,
};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::{fold_gutter_gtk, reader_tags, source_highlight, LinuxApp};

const FILE_WATCH_POLL_MS: u32 = 1500;

/// Per-tab external disk change tracking state.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TabWatchState {
    pub(crate) last_known: Option<FileStamp>,
    pub(crate) last_notified_conflict: Option<FileStamp>,
    pub(crate) notified_missing: bool,
}

impl TabWatchState {
    /// Initializes watch state from an optional file path on disk.
    pub(crate) fn from_path(path: Option<&str>) -> Self {
        Self {
            last_known: path.and_then(FileStamp::read_from_path),
            last_notified_conflict: None,
            notified_missing: false,
        }
    }

    /// Evaluates external disk changes against this tab's last-known stamp.
    pub(crate) fn poll_stamp(
        &self,
        current: Option<FileStamp>,
        dirty: bool,
    ) -> ExternalChangeAction {
        evaluate_external_change(
            self.last_known,
            current,
            dirty,
            self.last_notified_conflict,
            self.notified_missing,
        )
    }

    /// Records that the in-memory buffer is now synchronized with `stamp` on disk.
    pub(crate) fn mark_synced(&mut self, stamp: FileStamp) {
        self.last_known = Some(stamp);
        self.last_notified_conflict = None;
        self.notified_missing = false;
    }

    /// Records that a dirty-tab conflict was surfaced for `stamp`.
    pub(crate) fn mark_conflict(&mut self, stamp: FileStamp) {
        self.last_notified_conflict = Some(stamp);
        self.notified_missing = false;
    }

    /// Records that a missing-file notice was surfaced.
    pub(crate) fn mark_missing(&mut self) {
        self.notified_missing = true;
    }
}

/// Picks the companion tab index for Split-View Two-Document Compare, or `None` if `< 2` tabs.
pub(crate) fn choose_compare_partner(active_idx: usize, tab_count: usize) -> Option<usize> {
    if tab_count < 2 || active_idx >= tab_count {
        return None;
    }
    Some((active_idx + 1) % tab_count)
}

/// Reconciles `SplitCompareSession` after removing tab `closed_idx` (leaving `remaining_tabs`).
/// Also prevents self-compare if the post-close `new_active_idx` lands on `right_tab`.
pub(crate) fn reconcile_compare_after_tab_close(
    session: &mut SplitCompareSession,
    closed_idx: usize,
    remaining_tabs: usize,
    new_active_idx: Option<usize>,
) {
    match session.mode {
        SecondaryPaneMode::Off => {}
        SecondaryPaneMode::CloneActive => {
            if remaining_tabs == 0 {
                session.exit();
            }
        }
        SecondaryPaneMode::CompareTab { right_tab } => {
            if remaining_tabs < 2 || closed_idx == right_tab {
                session.exit();
                return;
            }
            let adjusted = if closed_idx < right_tab {
                right_tab.saturating_sub(1)
            } else {
                right_tab
            };
            if adjusted >= remaining_tabs || Some(adjusted) == new_active_idx {
                session.exit();
            } else {
                session.mode = SecondaryPaneMode::CompareTab {
                    right_tab: adjusted,
                };
            }
        }
    }
}

/// Computes the next/previous diff hunk target as `(line_0based, line_1based)` from a 0-based cursor line.
pub(crate) fn compute_hunk_jump_target_0based(
    session: &SplitCompareSession,
    cur_line_0based: usize,
    forward: bool,
) -> Option<(usize, usize)> {
    let cur_1based = cur_line_0based.saturating_add(1);
    let target_1based = if forward {
        session.next_hunk_line(cur_1based)?
    } else {
        session.prev_hunk_line(cur_1based)?
    };
    Some((
        outline_entry_target_line_0based(target_1based),
        target_1based,
    ))
}

/// Formats a concise status bar summary for Split-View Two-Document Compare.
pub(crate) fn build_compare_status_notice(
    left_title: &str,
    right_title: &str,
    summary: &DiffSummary,
    hunk_count: usize,
) -> String {
    if summary.is_identical {
        format!("Compare: {left_title} ↔ {right_title} — identical (Esc to exit)")
    } else {
        let noun = if hunk_count == 1 { "hunk" } else { "hunks" };
        format!(
            "Compare: {left_title} ↔ {right_title} (+{} / -{}, {hunk_count} {noun} — Alt+F7 next, Esc exit)",
            summary.added, summary.removed
        )
    }
}

/// Starts the periodic GTK file-change watcher timer (skipped in `--benchmark-exit`).
pub(crate) unsafe fn start_watch_timer(app: &mut LinuxApp, app_ptr: GPointer) {
    if !app.benchmark_exit && app.watch_timer_id == 0 {
        app.watch_timer_id =
            (app.gtk.g_timeout_add)(FILE_WATCH_POLL_MS, on_file_watch_tick, app_ptr);
    }
}

/// Cancels the periodic GTK file-change watcher timer if active.
pub(crate) unsafe fn cancel_watch_timer(app: &mut LinuxApp) {
    if app.watch_timer_id != 0 {
        (app.gtk.g_source_remove)(app.watch_timer_id);
        app.watch_timer_id = 0;
    }
}

/// Refreshes the active tab's on-disk `FileStamp` after a local save so self-saves never auto-reload.
pub(crate) unsafe fn sync_active_watch_stamp(app: &mut LinuxApp) {
    if let Some(tab) = app.active_index().and_then(|idx| app.tabs.get_mut(idx)) {
        if let Some(stamp) = tab.path.as_deref().and_then(FileStamp::read_from_path) {
            tab.watch.mark_synced(stamp);
        }
    }
}

/// Checks tab `idx` for external disk changes and auto-reloads clean files or notifies conflicts.
pub(crate) unsafe fn check_tab_external_change(app: &mut LinuxApp, idx: usize) {
    let Some(t) = app.tabs.get(idx) else {
        return;
    };
    let Some(path) = t.path.clone() else {
        return;
    };
    let (title, watch) = (t.title.clone(), t.watch);
    let dirty = is_tab_unsaved(t.dirty, t.meta_dirty, false);
    let current = FileStamp::read_from_path(&path);
    match watch.poll_stamp(current, dirty) {
        ExternalChangeAction::Unchanged => {
            if current.is_some() {
                if let Some(t) = app.tabs.get_mut(idx) {
                    t.watch.notified_missing = false;
                }
            }
        }
        ExternalChangeAction::AutoReload(stamp) => {
            if reload_tab_from_disk_inner(app, idx, &path, Some(stamp)) {
                crate::linux::window_and_tail_gtk::on_tab_reloaded(app, idx);
                set_status_notice(app, &format!("Reloaded external changes: {title}"));
            }
        }
        ExternalChangeAction::NotifyConflict(stamp) => {
            if let Some(t) = app.tabs.get_mut(idx) {
                t.watch.mark_conflict(stamp);
            }
            let msg = format!(
                "External disk change in {title} — use Command Palette (Reload from Disk) or Save"
            );
            set_status_notice(app, &msg);
        }
        ExternalChangeAction::FileMissing => {
            if let Some(t) = app.tabs.get_mut(idx) {
                t.watch.mark_missing();
            }
            set_status_notice(app, &format!("File removed or moved on disk: {title}"));
        }
    }
}

/// Reloads the active tab from disk on explicit user command (resolving conflicts or refreshing).
pub(crate) unsafe fn reload_active_tab_from_disk(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let Some(path) = app.tabs.get(idx).and_then(|t| t.path.clone()) else {
        set_status_notice(app, "Active tab has no file on disk to reload.");
        return;
    };
    let title = app.tabs[idx].title.clone();
    let stamp = FileStamp::read_from_path(&path);
    if reload_tab_from_disk_inner(app, idx, &path, stamp) {
        set_status_notice(app, &format!("Reloaded from disk: {title}"));
    }
}

pub(crate) unsafe fn reload_tab_from_disk_inner(
    app: &mut LinuxApp,
    idx: usize,
    path: &str,
    stamp: Option<FileStamp>,
) -> bool {
    let pre_read_stamp = stamp.or_else(|| FileStamp::read_from_path(path));
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            set_status_notice(app, &format!("Reload failed ({path}): {e}"));
            return false;
        }
    };
    let fs_ro = std::fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    let (text, encoding, line_ending, mut is_ro) =
        match notezero::core::onenote::try_extract_onenote(Some(path), &bytes) {
            Some(Ok(md)) => (md, Encoding::Utf8, LineEnding::Lf, true),
            Some(Err(err)) => {
                set_status_notice(app, &format!("Reload failed ({path}): {err}"));
                return false;
            }
            None => {
                let dec = match app.force_encoding {
                    Some(enc) => decode_bytes_with(&bytes, enc),
                    None => decode_bytes(&bytes),
                };
                (dec.text, dec.encoding, dec.line_ending, fs_ro)
            }
        };
    if text.as_bytes().contains(&0) {
        is_ro = true;
    }
    let Some(tab) = app.tabs.get_mut(idx) else {
        return false;
    };
    let src_view = tab.src_view;
    tab.fold.unfold_all();
    tab.multi_cursor.clear();
    tab.revealed_secrets.clear();
    tab.full_text = crate::linux::large_file_gtk::tab_cached_text(&text);
    tab.stats = notezero::core::encoding::compute_stats(&text);
    tab.encoding = encoding;
    tab.line_ending = line_ending;
    tab.format = detect_format(Some(path), &text);
    tab.clear_dirty();
    tab.read_only = is_ro;
    reset_undo_for_reload(&mut tab.undo, &text, is_large_file(text.len()));
    tab.ast_cache = IncrementalReaderCache::new();
    if let Some(st) = pre_read_stamp {
        tab.watch.mark_synced(st);
    }

    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    {
        let _suppress = crate::linux::gtk_ffi::SuppressChangeGuard::enter();
        (app.gtk.gtk_text_view_set_editable)(src_view, if is_ro { 0 } else { 1 });
        app.gtk.write_buffer(src_buf, &text);
        source_highlight::apply_live_syntax(&app.gtk, src_buf, Some(path), &text, app.theme);
    }
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.refresh_reader_and_status(idx);
    true
}

/// Toggles Split-View Two-Document Compare between the active tab and the next tab (`Ctrl+Alt+D`).
pub(crate) unsafe fn toggle_split_compare(app: &mut LinuxApp) {
    if matches!(app.split_compare.mode, SecondaryPaneMode::CompareTab { .. }) {
        exit_split_compare(app);
        return;
    }
    let Some(idx) = app.active_index() else {
        return;
    };
    let Some(partner) = choose_compare_partner(idx, app.tabs.len()) else {
        set_status_notice(app, "Open at least 2 tabs to use Split-View Compare.");
        return;
    };
    app.split_compare.start_compare(partner);
    app.mode = ReaderMode::Split;
    app.apply_mode_to_all_tabs();
    app.status_notice = None;
    app.refresh_reader_and_status(idx);
}

/// Toggles Clone Active Tab to Other View (`Ctrl+Alt+C`).
pub(crate) unsafe fn toggle_clone_view(app: &mut LinuxApp) {
    if app.split_compare.mode == SecondaryPaneMode::CloneActive {
        exit_split_compare(app);
        return;
    }
    let Some(idx) = app.active_index() else {
        return;
    };
    app.split_compare.start_clone();
    app.mode = ReaderMode::Split;
    app.apply_mode_to_all_tabs();
    app.status_notice = None;
    app.refresh_reader_and_status(idx);
}

/// Exits Split-View Compare or Clone View and restores standard Reader View.
pub(crate) unsafe fn exit_split_compare(app: &mut LinuxApp) {
    if !app.split_compare.is_active() {
        set_status_notice(app, "Split Compare / Clone view is not active");
        return;
    }
    app.split_compare.exit();
    set_status_notice(app, "Exited Split Compare / Clone view");
    if let Some(idx) = app.active_index() {
        app.refresh_reader_and_status(idx);
    }
}

/// Jumps to the next (`forward = true`) or previous diff hunk in Split-View Compare (`Alt+F7`).
pub(crate) unsafe fn navigate_diff_hunk(app: &mut LinuxApp, forward: bool) {
    if !matches!(app.split_compare.mode, SecondaryPaneMode::CompareTab { .. }) {
        set_status_notice(
            app,
            "Start Split-View Compare (Ctrl+Alt+D) to jump between hunks.",
        );
        return;
    }
    let Some(idx) = app.active_index() else {
        return;
    };
    let cur_line0 = current_cursor_line_0based(app, idx);
    let Some((target0, target1)) =
        compute_hunk_jump_target_0based(&app.split_compare, cur_line0, forward)
    else {
        set_status_notice(app, "No differences to jump to.");
        return;
    };
    jump_active_tab_to_line(app, target0);
    set_status_notice(app, &format!("Diff hunk at line {target1}"));
}

/// Reconciles `SplitCompareSession` after a tab at `closed_idx` has been removed from `app.tabs`.
pub(crate) unsafe fn on_tab_closed(app: &mut LinuxApp, closed_idx: usize) {
    let was_active = app.split_compare.is_active();
    let new_active = app.active_index();
    reconcile_compare_after_tab_close(
        &mut app.split_compare,
        closed_idx,
        app.tabs.len(),
        new_active,
    );
    if was_active {
        if !app.split_compare.is_active() {
            app.status_notice = None;
        }
        if let Some(idx) = new_active {
            app.refresh_reader_and_status(idx);
        }
    }
}

/// Renders the live Split-View Compare or Clone document into `tab.rdr_view` when active.
pub(crate) unsafe fn render_compare_or_clone_if_active(app: &mut LinuxApp, idx: usize) {
    if !app.split_compare.is_active() || idx >= app.tabs.len() {
        return;
    }
    let (doc, status_msg) = match app.split_compare.mode {
        SecondaryPaneMode::Off => return,
        SecondaryPaneMode::CompareTab { right_tab } => {
            let Some(partner) = (if right_tab < app.tabs.len() && right_tab != idx {
                Some(right_tab)
            } else {
                choose_compare_partner(idx, app.tabs.len())
            }) else {
                app.split_compare.exit();
                return;
            };
            app.split_compare.mode = SecondaryPaneMode::CompareTab { right_tab: partner };
            let left_title = app.tabs[idx].title.clone();
            let right_title = app.tabs[partner].title.clone();
            let left_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
            let right_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[partner]);
            let (doc, summary, hunks) =
                build_two_doc_compare_document(&left_title, &left_text, &right_title, &right_text);
            let hunk_count = hunks.len();
            app.split_compare.set_hunks(hunks);
            let msg = build_compare_status_notice(&left_title, &right_title, &summary, hunk_count);
            (doc, msg)
        }
        SecondaryPaneMode::CloneActive => {
            let title = app.tabs[idx].title.clone();
            let text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
            (
                build_clone_document(&title, &text),
                format!("Clone View: {title} (Esc to exit)"),
            )
        }
    };
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].rdr_view);
    let (hits, headings) = reader_tags::render_document_rich(
        &app.gtk,
        rdr_buf,
        &doc,
        app.theme,
        &app.tabs[idx].revealed_secrets,
        app.tabs[idx].path.as_deref(),
    );
    app.tabs[idx].reader_hits = hits;
    app.tabs[idx].reader_headings = headings;
    if app.status_notice.is_none() {
        (app.gtk.gtk_label_set_text)(app.status_label, cstr(&status_msg).as_ptr());
    }
}

unsafe extern "C" fn on_file_watch_tick(data: GPointer) -> c_int {
    if data.is_null() {
        return 0;
    }
    let app = &mut *(data as *mut LinuxApp);
    if let Some(idx) = app.active_index() {
        check_tab_external_change(app, idx);
    }
    crate::linux::window_and_tail_gtk::on_periodic_tick(app);
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(secs: u64, size: u64) -> FileStamp {
        FileStamp {
            mtime_secs: secs,
            mtime_nanos: 0,
            size,
        }
    }

    #[test]
    fn tab_watch_state_handles_clean_reload_dirty_conflict_and_missing_cycle() {
        let mut st = TabWatchState {
            last_known: Some(stamp(100, 50)),
            last_notified_conflict: None,
            notified_missing: false,
        };
        assert_eq!(
            st.poll_stamp(Some(stamp(100, 50)), false),
            ExternalChangeAction::Unchanged
        );

        let next = stamp(101, 64);
        assert_eq!(
            st.poll_stamp(Some(next), false),
            ExternalChangeAction::AutoReload(next)
        );
        st.mark_synced(next);
        assert_eq!(
            st.poll_stamp(Some(next), false),
            ExternalChangeAction::Unchanged
        );

        let conflict = stamp(102, 80);
        assert_eq!(
            st.poll_stamp(Some(conflict), true),
            ExternalChangeAction::NotifyConflict(conflict)
        );
        st.mark_conflict(conflict);
        assert_eq!(
            st.poll_stamp(Some(conflict), true),
            ExternalChangeAction::Unchanged
        );

        let conflict2 = stamp(103, 90);
        assert_eq!(
            st.poll_stamp(Some(conflict2), true),
            ExternalChangeAction::NotifyConflict(conflict2)
        );

        assert_eq!(
            st.poll_stamp(None, false),
            ExternalChangeAction::FileMissing
        );
        st.mark_missing();
        assert_eq!(st.poll_stamp(None, false), ExternalChangeAction::Unchanged);

        let recreated = stamp(104, 12);
        assert_eq!(
            st.poll_stamp(Some(recreated), false),
            ExternalChangeAction::AutoReload(recreated)
        );
        st.mark_synced(recreated);
        assert!(!st.notified_missing);
        assert_eq!(st.last_notified_conflict, None);
    }

    #[test]
    fn choose_compare_partner_wraps_and_rejects_single_tab() {
        assert_eq!(choose_compare_partner(0, 0), None);
        assert_eq!(choose_compare_partner(0, 1), None);
        assert_eq!(choose_compare_partner(2, 2), None);
        assert_eq!(choose_compare_partner(0, 2), Some(1));
        assert_eq!(choose_compare_partner(1, 2), Some(0));
        assert_eq!(choose_compare_partner(2, 3), Some(0));
    }

    #[test]
    fn reconcile_compare_after_tab_close_adjusts_or_exits_safely() {
        let mut s = SplitCompareSession::default();
        s.start_compare(2);
        reconcile_compare_after_tab_close(&mut s, 0, 2, Some(0));
        assert_eq!(s.mode, SecondaryPaneMode::CompareTab { right_tab: 1 });

        // Closing left tab when right_tab shifts onto new_active_idx prevents self-compare.
        s.start_compare(1);
        reconcile_compare_after_tab_close(&mut s, 0, 2, Some(0));
        assert_eq!(s.mode, SecondaryPaneMode::Off);

        // Closing right_tab directly exits compare even when >= 2 tabs remain.
        s.start_compare(2);
        reconcile_compare_after_tab_close(&mut s, 2, 2, Some(0));
        assert_eq!(s.mode, SecondaryPaneMode::Off);

        s.start_clone();
        reconcile_compare_after_tab_close(&mut s, 0, 1, Some(0));
        assert_eq!(s.mode, SecondaryPaneMode::CloneActive);
        reconcile_compare_after_tab_close(&mut s, 0, 0, None);
        assert_eq!(s.mode, SecondaryPaneMode::Off);
    }

    #[test]
    fn compute_hunk_jump_target_bridges_0based_cursor_and_1based_hunks() {
        assert_eq!(TabWatchState::from_path(None).last_known, None);
        let left = "a\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\nl\n";
        let right = "a\nB\nc\nd\ne\nf\ng\nh\ni\nJ\nk\nl\n";
        let (_doc, summary, hunks) =
            build_two_doc_compare_document("left.txt", left, "right.txt", right);
        assert!(hunks.len() >= 2);

        let mut s = SplitCompareSession::default();
        s.start_compare(1);
        assert_eq!(compute_hunk_jump_target_0based(&s, 0, true), None);
        s.set_hunks(hunks.clone());

        let (jump0, jump1) = compute_hunk_jump_target_0based(&s, 0, true).expect("next hunk");
        assert_eq!(jump1, hunks[1]);
        assert_eq!(jump0, hunks[1].saturating_sub(1));

        let (prev0, prev1) = compute_hunk_jump_target_0based(&s, jump0, false).expect("prev hunk");
        assert_eq!(prev1, hunks[0]);
        assert_eq!(prev0, hunks[0].saturating_sub(1));

        let notice = build_compare_status_notice("left.txt", "right.txt", &summary, hunks.len());
        assert!(
            notice.contains("left.txt") && notice.contains("right.txt") && notice.contains("hunks")
        );
        let (_d2, same, _h2) = build_two_doc_compare_document("a.txt", "x\n", "b.txt", "x\n");
        assert!(build_compare_status_notice("a.txt", "b.txt", &same, 0).contains("identical"));
    }
}
