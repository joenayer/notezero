//! Linux GTK 3 Notepad / Notepad++ workflow parity:
//! - Insert Time/Date (`F5`, Win32 `IDM_EDIT_TIME_DATE` `HH:MM MM/DD/YYYY` format)
//! - Save All Open Tabs (`Ctrl+Alt+S`, Win32 `IDM_FILE_SAVE_ALL`)
//! - Fold All Regions (`Ctrl+Alt+0`, Win32 `IDM_VIEW_FOLD_ALL`)

use std::ffi::{c_char, c_int, c_long};
use std::path::Path;

use notezero::core::encoding::encode_bytes;
use notezero::core::file_watch::FileStamp;
use notezero::core::onenote::is_onenote_extension;

use crate::linux::gtk_ffi::{cstr, GtkTextIter, SuppressChangeGuard};
use crate::linux::reader_interactive::{
    record_undo_transition, reject_if_read_only, set_status_notice,
};
use crate::linux::watch_and_compare_gtk::TabWatchState;
use crate::linux::{fold_gutter_gtk, search_badge_gtk, session_io, source_highlight, LinuxApp};

#[repr(C)]
struct LibcTm {
    tm_sec: c_int,
    tm_min: c_int,
    tm_hour: c_int,
    tm_mday: c_int,
    tm_mon: c_int,
    tm_year: c_int,
    tm_wday: c_int,
    tm_yday: c_int,
    tm_isdst: c_int,
    tm_gmtoff: c_long,
    tm_zone: *const c_char,
}

extern "C" {
    fn time(tloc: *mut c_long) -> c_long;
    fn localtime_r(timep: *const c_long, result: *mut LibcTm) -> *mut LibcTm;
}

/// Summary counters for Save All Open Tabs (`Ctrl+Alt+S`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SaveAllCounts {
    pub(crate) saved: usize,
    pub(crate) skipped_untitled: usize,
    pub(crate) skipped_readonly: usize,
    pub(crate) skipped_conflict: usize,
    pub(crate) skipped_lossy: usize,
    pub(crate) failed: usize,
}

/// Formats local timestamp components in classic Windows Notepad `HH:MM MM/DD/YYYY` format.
pub(crate) fn format_timestamp_parts(
    hour: u32,
    min: u32,
    month: u32,
    day: u32,
    year: u32,
) -> String {
    format!("{hour:02}:{min:02} {month:02}/{day:02}/{year:04}")
}

/// Returns the current local wall-clock timestamp in `HH:MM MM/DD/YYYY` format (thread-safe).
pub(crate) fn format_local_timestamp() -> String {
    unsafe {
        let now = time(std::ptr::null_mut());
        if now == -1 {
            return format_timestamp_parts(0, 0, 1, 1, 1970);
        }
        let mut tm: LibcTm = std::mem::zeroed();
        if localtime_r(&now, &mut tm).is_null() {
            return format_timestamp_parts(0, 0, 1, 1, 1970);
        }
        let hour = tm.tm_hour.clamp(0, 23) as u32;
        let min = tm.tm_min.clamp(0, 59) as u32;
        let month = tm.tm_mon.saturating_add(1).clamp(1, 12) as u32;
        let day = tm.tm_mday.clamp(1, 31) as u32;
        let year = tm.tm_year.saturating_add(1900).max(0) as u32;
        format_timestamp_parts(hour, min, month, day, year)
    }
}

/// Formats a concise status-bar summary after Save All Tabs (`Ctrl+Alt+S`).
pub(crate) fn format_save_all_notice(c: SaveAllCounts) -> String {
    if c.saved == 0
        && c.skipped_untitled == 0
        && c.skipped_readonly == 0
        && c.skipped_conflict == 0
        && c.skipped_lossy == 0
        && c.failed == 0
    {
        return "All tabs already saved".to_owned();
    }
    let mut notes: Vec<String> = Vec::new();
    if c.skipped_untitled > 0 {
        notes.push(format!("{} untitled skipped", c.skipped_untitled));
    }
    if c.skipped_readonly > 0 {
        notes.push(format!("{} read-only skipped", c.skipped_readonly));
    }
    if c.skipped_conflict > 0 {
        notes.push(format!("{} modified externally", c.skipped_conflict));
    }
    if c.skipped_lossy > 0 {
        notes.push(format!("{} lossy encoding skipped", c.skipped_lossy));
    }
    if c.failed > 0 {
        notes.push(format!("{} failed", c.failed));
    }
    let unit = if c.saved == 1 { "tab" } else { "tabs" };
    if notes.is_empty() {
        format!("Saved {} {unit}", c.saved)
    } else if c.saved == 0 {
        format!("No tabs saved ({})", notes.join(", "))
    } else {
        format!("Saved {} {unit} ({})", c.saved, notes.join(", "))
    }
}

/// Formats a concise status-bar summary after Fold All Regions (`Ctrl+Alt+0`).
pub(crate) fn format_fold_all_notice(folded_count: usize) -> String {
    if folded_count == 0 {
        "No foldable regions in document".to_owned()
    } else if folded_count == 1 {
        "Folded 1 region".to_owned()
    } else {
        format!("Folded {folded_count} regions")
    }
}

/// Inserts the local timestamp (`HH:MM MM/DD/YYYY`) at the cursor or replaces the active
/// selection in the active Linux tab (`F5`), preserving folded regions losslessly.
pub(crate) unsafe fn insert_time_date_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reject_if_read_only(app, idx) {
        return;
    }
    let src_view = app.tabs[idx].src_view;
    if src_view.is_null() {
        return;
    }
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    if src_buf.is_null() {
        return;
    }

    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let stamp = format_local_timestamp();
    {
        let _suppress = SuppressChangeGuard::enter();
        (app.gtk.gtk_text_buffer_begin_user_action)(src_buf);
        let mut sel_start = GtkTextIter::zeroed();
        let mut sel_end = GtkTextIter::zeroed();
        if (app.gtk.gtk_text_buffer_get_selection_bounds)(src_buf, &mut sel_start, &mut sel_end)
            != 0
        {
            (app.gtk.gtk_text_buffer_delete)(src_buf, &mut sel_start, &mut sel_end);
        }
        let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
        if !mark.is_null() {
            let mut insert_iter = GtkTextIter::zeroed();
            (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut insert_iter, mark);
            (app.gtk.gtk_text_buffer_insert)(
                src_buf,
                &mut insert_iter,
                stamp.as_ptr().cast(),
                stamp.len() as c_int,
            );
        }
        (app.gtk.gtk_text_buffer_end_user_action)(src_buf);
    }

    let edited_visible = app.gtk.read_buffer(src_buf);
    let reconciled = fold_gutter_gtk::reconcile_linux_edit(&mut app.tabs[idx], &edited_visible);
    fold_gutter_gtk::sync_reprojected_if_needed(app, idx, &edited_visible, &reconciled);
    let new_text = reconciled.full_text;
    source_highlight::refresh_tab_syntax(app, idx);
    record_undo_transition(&mut app.tabs[idx], &old_text, &new_text);
    app.last_find_char_offset = None;
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    if app.find_visible {
        search_badge_gtk::refresh_find_badge_for_tab(app, idx);
    }
    let notice = format!("Inserted timestamp: {stamp}");
    set_status_notice(app, &notice);
}

/// Saves every dirty disk-backed writable tab atomically without modal dialogs (`Ctrl+Alt+S`).
/// Skips untitled, read-only/OneNote, externally modified, and lossy-encoding tabs safely.
pub(crate) unsafe fn save_all_tabs(app: &mut LinuxApp) {
    let mut counts = SaveAllCounts::default();

    for i in 0..app.tabs.len() {
        if !app.tabs[i].dirty && !app.tabs[i].meta_dirty {
            continue;
        }
        if app.tabs[i].read_only || is_onenote_extension(app.tabs[i].path.as_deref()) {
            counts.skipped_readonly += 1;
            continue;
        }
        let Some(path) = app.tabs[i].path.clone() else {
            counts.skipped_untitled += 1;
            continue;
        };
        if let Some(expected) = app.tabs[i].watch.last_known {
            if FileStamp::read_from_path(&path) != Some(expected) {
                counts.skipped_conflict += 1;
                continue;
            }
        }
        let text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[i]);
        let (bytes, lossy) = encode_bytes(&text, app.tabs[i].encoding, app.tabs[i].line_ending);
        if lossy {
            counts.skipped_lossy += 1;
            continue;
        }
        match session_io::atomic_write_file(Path::new(&path), &bytes) {
            Ok(()) => {
                app.tabs[i].dirty = false;
                app.tabs[i].meta_dirty = false;
                app.tabs[i].undo.mark_saved();
                app.tabs[i].watch = TabWatchState::from_path(Some(&path));
                if !app.notebook.is_null() && !app.tabs[i].page_root.is_null() {
                    let lbl = cstr(&session_io::format_tab_label(&app.tabs[i].title, false));
                    (app.gtk.gtk_notebook_set_tab_label_text)(
                        app.notebook,
                        app.tabs[i].page_root,
                        lbl.as_ptr(),
                    );
                }
                counts.saved += 1;
            }
            Err(e) => {
                eprintln!("notezero: Save All failed ({path}): {e}");
                counts.failed += 1;
            }
        }
    }

    if counts.saved > 0 {
        if let Some(active) = app.active_index() {
            app.refresh_reader_and_status(active);
        }
        session_io::mark_session_dirty(app);
    }
    let notice = format_save_all_notice(counts);
    set_status_notice(app, &notice);
}

/// Collapses all detected code/heading fold regions in the active Linux tab (`Ctrl+Alt+0`).
pub(crate) unsafe fn fold_all_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let full = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let regions = fold_gutter_gtk::tab_fold_regions(&full, app.tabs[idx].path.as_deref());
    if regions.is_empty() {
        if app.tabs[idx].fold.collapsed_count() > 0 {
            app.tabs[idx].full_text = full;
            app.tabs[idx].fold.unfold_all();
            app.last_find_char_offset = None;
            fold_gutter_gtk::reload_projected_buffer(app, idx);
            fold_gutter_gtk::queue_gutter_redraw(app, idx);
        }
        set_status_notice(app, "No foldable regions in document");
        return;
    }
    app.tabs[idx].full_text = full;
    app.tabs[idx].fold.fold_all(&regions);
    let folded_count = app.tabs[idx].fold.collapsed_count();
    app.last_find_char_offset = None;
    fold_gutter_gtk::reload_projected_buffer(app, idx);
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    let notice = format_fold_all_notice(folded_count);
    set_status_notice(app, &notice);
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::code_fold::FoldState;

    #[test]
    fn linux_workflow_ops_timestamp_save_all_and_fold_all_parity() {
        // 1. Timestamp formatting matches Win32 Notepad `HH:MM MM/DD/YYYY` byte-for-byte.
        assert_eq!(format_timestamp_parts(0, 0, 1, 1, 1970), "00:00 01/01/1970");
        assert_eq!(format_timestamp_parts(9, 5, 1, 7, 2026), "09:05 01/07/2026");
        assert_eq!(
            format_timestamp_parts(23, 59, 12, 31, 2026),
            "23:59 12/31/2026"
        );
        let live = format_local_timestamp();
        assert_eq!(live.len(), 16);
        assert_eq!(&live[2..3], ":");
        assert_eq!(&live[5..6], " ");
        assert_eq!(&live[8..9], "/");
        assert_eq!(&live[11..12], "/");

        // 2. Save All notice covers clean, single/plural saved, untitled, read-only,
        // external conflict, lossy encoding, and I/O failures.
        assert_eq!(
            format_save_all_notice(SaveAllCounts::default()),
            "All tabs already saved"
        );
        assert_eq!(
            format_save_all_notice(SaveAllCounts {
                saved: 1,
                ..Default::default()
            }),
            "Saved 1 tab"
        );
        assert_eq!(
            format_save_all_notice(SaveAllCounts {
                saved: 3,
                ..Default::default()
            }),
            "Saved 3 tabs"
        );
        assert_eq!(
            format_save_all_notice(SaveAllCounts {
                saved: 2,
                skipped_untitled: 1,
                ..Default::default()
            }),
            "Saved 2 tabs (1 untitled skipped)"
        );
        assert_eq!(
            format_save_all_notice(SaveAllCounts {
                skipped_untitled: 2,
                skipped_readonly: 1,
                skipped_conflict: 1,
                skipped_lossy: 1,
                ..Default::default()
            }),
            "No tabs saved (2 untitled skipped, 1 read-only skipped, 1 modified externally, 1 lossy encoding skipped)"
        );
        assert_eq!(
            format_save_all_notice(SaveAllCounts {
                saved: 1,
                failed: 1,
                ..Default::default()
            }),
            "Saved 1 tab (1 failed)"
        );

        // 3. Fold All notice and FoldState::fold_all integration.
        assert_eq!(format_fold_all_notice(0), "No foldable regions in document");
        assert_eq!(format_fold_all_notice(1), "Folded 1 region");
        assert_eq!(format_fold_all_notice(4), "Folded 4 regions");

        let code = "fn a() {\n    let x = 1;\n}\nfn b() {\n    let y = 2;\n}\n";
        let regions = fold_gutter_gtk::tab_fold_regions(code, Some("demo.rs"));
        let mut fold = FoldState::default();
        fold.fold_all(&regions);
        assert_eq!(fold.collapsed_count(), 2);
        assert_eq!(
            format_fold_all_notice(fold.collapsed_count()),
            "Folded 2 regions"
        );
    }
}
