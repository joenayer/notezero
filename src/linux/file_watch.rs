//! External-change guard for Linux GTK 3: reloads clean tabs, warns about dirty ones, and asks
//! before a save replaces a version this tab has never seen. The decisions live in
//! `core::file_watch`; this file reads the disk on window focus and on a slow GLib timer.

use std::ffi::c_int;
use std::path::Path;

use notezero::core::file_watch::{map_char_offset, DiskBaseline, ExternalChangeAction, FileStamp};

use crate::linux::dialogs::{confirm_data_loss, confirm_open};
use crate::linux::gtk_ffi::GTK_TEXT_WINDOW_TEXT;
use crate::linux::gtk_ffi::{GCallback, GPointer, GtkLib, GtkTextBuffer, GtkTextIter, GtkWidget};
use crate::linux::{load_file, reader_interactive, LinuxApp, LinuxTab, LoadedFile};

/// Poll interval (ms) between disk checks: one `stat` of the active tab's file (matches Win32).
const FILE_WATCH_POLL_MS: u32 = 2000;

impl LinuxApp {
    /// Opens `file` in a new tab that knows which disk version it shows.
    pub(crate) unsafe fn add_loaded_tab(&mut self, path: String, file: &LoadedFile) {
        self.add_tab(Some(path), &file.text, file.encoding, file.line_ending);
        if let Some(tab) = self.tabs.last_mut() {
            tab.disk = DiskBaseline::synced(file.stamp);
            tab.read_only = file.read_only;
            (self.gtk.gtk_text_view_set_editable)(tab.src_view, c_int::from(!file.read_only));
        }
        if let Some(idx) = self.active_index().filter(|_| file.read_only) {
            reader_interactive::refresh_reader_and_status(self, idx);
        }
    }
}

/// Starts checking the active tab's file on window focus and every `FILE_WATCH_POLL_MS`.
pub(crate) unsafe fn start(app: &mut LinuxApp) {
    let app_ptr: GPointer = (app as *mut LinuxApp).cast();
    app.gtk.connect(
        app.window,
        "focus-in-event",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int, GCallback>(
            on_focus_in,
        ),
        app_ptr,
    );
    app.file_watch_source_id =
        (app.gtk.g_timeout_add)(FILE_WATCH_POLL_MS, on_file_watch_tick, app_ptr);
}

/// Removes the GLib timeout source (safe to call repeatedly).
pub(crate) unsafe fn stop(app: &mut LinuxApp) {
    let id = std::mem::take(&mut app.file_watch_source_id);
    if id != 0 {
        (app.gtk.g_source_remove)(id);
    }
}

unsafe extern "C" fn on_focus_in(_w: GPointer, _ev: GPointer, data: GPointer) -> c_int {
    check_active_tab(&mut *(data as *mut LinuxApp));
    0
}

unsafe extern "C" fn on_file_watch_tick(data: GPointer) -> c_int {
    check_active_tab(&mut *(data as *mut LinuxApp));
    1
}

unsafe fn check_active_tab(app: &mut LinuxApp) {
    if confirm_open() {
        return;
    }
    let Some(idx) = app.active_index() else {
        return;
    };
    let tab = &mut app.tabs[idx];
    let Some(path) = tab.path.clone() else {
        return;
    };
    let badge_before = tab.disk.badge();
    let title = tab.title.clone();
    let notice = match tab.disk.poll(FileStamp::read_from_path(&path), tab.dirty) {
        ExternalChangeAction::Unchanged if tab.disk.badge() == badge_before => return,
        ExternalChangeAction::Unchanged => None,
        ExternalChangeAction::AutoReload(stamp) => {
            // A tab opened with a forced encoding (`/A`) reloads the same way.
            let forced = app.force_encoding.filter(|enc| *enc == tab.encoding);
            match load_file(&path, forced) {
                Ok(file) => {
                    reload_tab(app, idx, file);
                    return;
                }
                Err(_) if !tab.disk.reload_failed(stamp) => return,
                Err(e) => Some(format!("{title} changed on disk but was not reloaded. {e}")),
            }
        }
        ExternalChangeAction::NotifyConflict(_) => Some(format!(
            "{title} changed on disk. Your unsaved edits are kept, and Save will ask first."
        )),
        ExternalChangeAction::FileMissing => Some(format!(
            "{title} was moved or deleted on disk. This tab still holds its text."
        )),
    };
    app.status_notice = notice;
    // Not `app.refresh_reader_and_status`: a disk check alone must not write the session journal.
    reader_interactive::refresh_reader_and_status(app, idx);
}

/// Replaces a clean tab's text with the version now on disk, keeping the caret and both scroll
/// positions on the text they were on.
unsafe fn reload_tab(app: &mut LinuxApp, idx: usize, file: LoadedFile) {
    let (src_view, rdr_view) = (app.tabs[idx].src_view, app.tabs[idx].rdr_view);
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let rdr_buf = (app.gtk.gtk_text_view_get_buffer)(rdr_view);
    let old_src = app.gtk.read_buffer(src_buf);
    let old_rdr = app.gtk.read_buffer(rdr_buf);
    let caret = caret_offset(&app.gtk, src_buf);
    let src_top = top_visible_offset(&app.gtk, src_view);
    let rdr_top = top_visible_offset(&app.gtk, rdr_view);

    app.suppress_change = true;
    app.gtk.write_buffer(src_buf, &file.text);
    app.suppress_change = false;
    (app.gtk.gtk_text_view_set_editable)(src_view, c_int::from(!file.read_only));

    let caret = map_char_offset(&old_src, &file.text, caret);
    let src_top = map_char_offset(&old_src, &file.text, src_top);
    let tab = &mut app.tabs[idx];
    tab.encoding = file.encoding;
    tab.line_ending = file.line_ending;
    tab.read_only = file.read_only;
    tab.dirty = false;
    tab.disk = DiskBaseline::synced(file.stamp);
    tab.undo.reset(file.text);
    // Revealed secrets are tracked by position, which may now belong to a different secret.
    tab.revealed_secrets.clear();
    let notice = file
        .notice
        .unwrap_or_else(|| format!("Reloaded {}: it changed on disk.", tab.title));
    app.last_find_char_offset = None;
    app.status_notice = Some(notice);
    crate::linux::source_highlight::refresh_tab_syntax(app, idx);
    app.refresh_reader_and_status(idx);

    let new_rdr = app.gtk.read_buffer(rdr_buf);
    let rdr_top = map_char_offset(&old_rdr, &new_rdr, rdr_top);
    restore_view(&app.gtk, src_view, src_top, caret);
    restore_view(&app.gtk, rdr_view, rdr_top, rdr_top);
}

unsafe fn caret_offset(gtk: &GtkLib, buf: GtkTextBuffer) -> usize {
    let mut it = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_mark)(buf, &mut it, (gtk.gtk_text_buffer_get_insert)(buf));
    (gtk.gtk_text_iter_get_offset)(&it).max(0) as usize
}

unsafe fn place_caret(gtk: &GtkLib, buf: GtkTextBuffer, offset: usize) {
    let mut it = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_iter_at_offset)(buf, &mut it, offset as c_int);
    (gtk.gtk_text_buffer_select_range)(buf, &it, &it);
}

unsafe fn top_visible_offset(gtk: &GtkLib, view: GtkWidget) -> usize {
    let (mut x, mut y): (c_int, c_int) = (0, 0);
    (gtk.gtk_text_view_window_to_buffer_coords)(view, GTK_TEXT_WINDOW_TEXT, 0, 0, &mut x, &mut y);
    let mut it = GtkTextIter::zeroed();
    (gtk.gtk_text_view_get_iter_at_location)(view, &mut it, x, y);
    (gtk.gtk_text_iter_get_offset)(&it).max(0) as usize
}

/// Scrolls `view` so `top` is its first visible character, then puts the caret at `caret`.
unsafe fn restore_view(gtk: &GtkLib, view: GtkWidget, top: usize, caret: usize) {
    let buf = (gtk.gtk_text_view_get_buffer)(view);
    if let Some(scroll_to_mark) = gtk.gtk_text_view_scroll_to_mark.filter(|_| top > 0) {
        // GTK copies the mark's position and scrolls once line heights are known, so the caret
        // can lend its mark and move on right away.
        place_caret(gtk, buf, top);
        scroll_to_mark(
            view,
            (gtk.gtk_text_buffer_get_insert)(buf),
            0.0,
            1,
            0.0,
            0.0,
        );
    }
    place_caret(gtk, buf, caret);
}

/// Returns `true` when writing tab `idx` to `path` is safe or the user agreed to replace the file.
pub(crate) unsafe fn confirm_overwrite(
    app: &LinuxApp,
    idx: usize,
    path: &str,
    picked_in_dialog: bool,
) -> bool {
    let current = FileStamp::read_from_path(path);
    let Some(reason) = app.tabs[idx]
        .disk
        .overwrite_warning(current, picked_in_dialog)
    else {
        return true;
    };
    let name = Path::new(path)
        .file_name()
        .map_or_else(|| path.into(), |n| n.to_string_lossy());
    confirm_data_loss(
        app,
        "Overwrite File? — NoteZero",
        &format!(
            "\"{name}\" {reason}\n\nOverwriting replaces the file on disk with the text in this tab.\n\
             To keep both, cancel and save under another name (Ctrl+Shift+S)."
        ),
        "Overwrite",
    )
}

/// A failed write may have left a truncated file behind. That is our change, not another
/// program's, and the tab now holds the only good copy: keep it dirty so it is never reloaded.
pub(crate) fn note_failed_save(tab: &mut LinuxTab, path: &str) {
    if tab.read_only || tab.path.is_none() {
        return;
    }
    tab.dirty = true;
    tab.undo.clear_saved();
    if tab.path.as_deref() == Some(path) {
        if let Some(now) = FileStamp::read_from_path(path) {
            tab.disk = DiskBaseline::synced(Some(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::encoding::{Encoding, LineEnding};
    use notezero::core::reader::DocFormat;
    use notezero::core::reader_cache::IncrementalReaderCache;
    use notezero::core::undo::UndoStack;

    /// A tab whose widgets are never touched, for logic that only reads and writes tab state.
    fn widgetless_tab(path: Option<&str>, text: &str) -> LinuxTab {
        let none = std::ptr::null_mut();
        LinuxTab {
            path: path.map(str::to_owned),
            title: "note.md".to_owned(),
            encoding: Encoding::Utf8,
            line_ending: LineEnding::Lf,
            format: DocFormat::PlainText,
            dirty: false,
            read_only: false,
            reader_hits: Vec::new(),
            reader_headings: Vec::new(),
            revealed_secrets: Vec::new(),
            page_root: none,
            paned: none,
            src_scroll: none,
            rdr_scroll: none,
            src_view: none,
            rdr_view: none,
            ast_cache: IncrementalReaderCache::new(),
            undo: UndoStack::with_budget(text.to_owned(), 8, 16),
            disk: DiskBaseline::default(),
        }
    }

    #[test]
    fn issue_100_load_file_reports_read_only_and_unreadable_files() {
        let dir = std::env::temp_dir().join(format!("nz_load_file_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let file = |name: &str, bytes: &[u8]| {
            let path = dir.join(name).to_string_lossy().into_owned();
            std::fs::write(&path, bytes).expect("write fixture");
            path
        };

        let plain = file("plain.md", b"# Hi\r\n");
        let loaded = load_file(&plain, None).expect("plain file loads");
        assert_eq!((loaded.text.as_str(), loaded.read_only), ("# Hi\n", false));
        assert_eq!(loaded.stamp, FileStamp::read_from_path(&plain));
        assert!(loaded.stamp.is_some() && loaded.notice.is_none());

        let mut perms = std::fs::metadata(&plain).expect("metadata").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&plain, perms).expect("make read-only");
        assert!(load_file(&plain, None).is_ok_and(|f| f.read_only && f.notice.is_some()));

        let nul = file("nul.txt", b"a\0b");
        assert!(load_file(&nul, None).is_ok_and(|f| f.read_only && f.notice.is_some()));

        let half_written = file("half.one", b"not a section yet");
        assert!(load_file(&half_written, None)
            .is_err_and(|e| e.starts_with("Failed to open OneNote (")));
        assert!(load_file(&dir.join("gone.md").to_string_lossy(), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn issue_100_failed_save_keeps_the_tab_dirty_and_is_not_an_external_change() {
        let path = std::env::temp_dir().join(format!("nz_failed_save_{}.md", std::process::id()));
        std::fs::write(&path, "full text").expect("write file");
        let path = path.to_string_lossy().into_owned();
        let mut tab = widgetless_tab(Some(&path), "full text");
        tab.disk = DiskBaseline::synced(FileStamp::read_from_path(&path));

        // The disk filled up: our write truncated the file, then failed.
        std::fs::write(&path, "full").expect("truncate file");
        note_failed_save(&mut tab, &path);
        assert!(tab.dirty && !tab.undo.is_at_saved());
        let now = FileStamp::read_from_path(&path);
        assert_eq!(
            tab.disk.poll(now, tab.dirty),
            ExternalChangeAction::Unchanged
        );
        assert_eq!(tab.disk.overwrite_warning(now, false), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn issue_100_edit_too_large_to_undo_never_counts_as_saved() {
        let mut tab = widgetless_tab(Some("note.md"), "small");
        assert!(tab.undo.is_at_saved());
        reader_interactive::record_undo_snapshot(&mut tab, "far too large for the budget");
        assert!(!tab.undo.is_at_saved());

        let mut tab = widgetless_tab(Some("note.md"), "small");
        reader_interactive::record_undo_transition(&mut tab, "small", "far too large again");
        assert!(!tab.undo.is_at_saved());
    }
}
