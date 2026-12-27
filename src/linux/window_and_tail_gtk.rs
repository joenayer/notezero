//! Linux GTK 3 Auto-Save, Follow Tail (Live Log Monitoring), New Window, and
//! Move Tab to New Window for Win32 / Notepad++ / Typora parity.
//!
//! Pure-Linux implementation (`0 B` Win64 PE delta) wiring `settings.auto_save` and
//! per-tab `follow_tail` into the existing 1500ms GTK file-watch timer.

use std::path::Path;
use std::process::{Command, Stdio};

use notezero::core::encoding::encode_bytes;
use notezero::core::file_watch::FileStamp;
use notezero::core::find_in_files::is_tab_unsaved;
use notezero::core::onenote::is_onenote_extension;

use crate::linux::gtk_ffi::{cstr, GtkTextIter};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::watch_and_compare_gtk::TabWatchState;
use crate::linux::{
    fold_gutter_gtk, large_file_gtk, session_io, settings_io_gtk, tab_ops_gtk,
    watch_and_compare_gtk, LinuxApp,
};

impl crate::linux::LinuxTab {
    /// Returns `true` when this Linux tab has unsaved text or metadata changes,
    /// mirroring Win32 `TabState::is_unsaved()` (Rule 138/139 parity).
    pub(crate) fn is_unsaved(&self) -> bool {
        is_tab_unsaved(self.dirty, self.meta_dirty, false)
    }
}

/// Returns `true` when a tab is eligible for quiet background auto-save.
///
/// Requires the tab to be modified (`dirty || meta_dirty`), writable (`!read_only`),
/// backed by a non-empty file path, and not a read-only OneNote `.one`/`.onepkg` file.
pub(crate) fn should_autosave_tab(
    dirty: bool,
    meta_dirty: bool,
    read_only: bool,
    path: Option<&str>,
) -> bool {
    if !is_tab_unsaved(dirty, meta_dirty, false) || read_only {
        return false;
    }
    let Some(p) = path.filter(|s| !s.trim().is_empty()) else {
        return false;
    };
    !is_onenote_extension(Some(p))
}

/// Builds argv for spawning a fresh NoteZero window (`--new-window`), preserving `--portable`
/// when active and placing `file_path` behind `--` so `-`-prefixed filenames are literal.
pub(crate) fn build_new_window_args(file_path: Option<&str>, portable: bool) -> Vec<String> {
    let mut args = vec!["--new-window".to_owned()];
    if portable {
        args.push("--portable".to_owned());
    }
    if let Some(p) = file_path.filter(|s| !s.trim().is_empty() && !s.contains('\0')) {
        args.push("--".to_owned());
        args.push(p.to_owned());
    }
    args
}

fn spawn_notezero_window(args: &[String]) -> Result<(), &'static str> {
    let exe = std::env::current_exe().map_err(|_| "Unable to locate NoteZero executable.")?;
    let mut child = Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Failed to launch new NoteZero window.")?;
    let _ = std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Quietly auto-saves all eligible dirty saved tabs without clobbering external disk edits
/// or lossy encodings. Returns the number of tabs saved.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
unsafe fn autosave_dirty_tabs(app: &mut LinuxApp) -> usize {
    let mut saved = 0usize;
    for i in 0..app.tabs.len() {
        let (dirty, meta_dirty, read_only, path_opt) = (
            app.tabs[i].dirty,
            app.tabs[i].meta_dirty,
            app.tabs[i].read_only,
            app.tabs[i].path.clone(),
        );
        if !should_autosave_tab(dirty, meta_dirty, read_only, path_opt.as_deref()) {
            continue;
        }
        let Some(path) = path_opt else {
            continue;
        };
        if let Some(expected) = app.tabs[i].watch.last_known {
            if FileStamp::read_from_path(&path) != Some(expected) {
                continue;
            }
        }
        let text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[i]);
        let (bytes, lossy) = encode_bytes(&text, app.tabs[i].encoding, app.tabs[i].line_ending);
        if lossy {
            continue;
        }
        if session_io::atomic_write_file(Path::new(&path), &bytes).is_ok() {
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
            saved += 1;
        }
    }
    if saved > 0 {
        if let Some(active) = app.active_index() {
            app.refresh_reader_and_status(active);
        }
        session_io::mark_session_dirty(app);
    }
    saved
}

/// Toggles background Auto-Save (`settings.auto_save`), persists `settings.ini`, and flushes
/// eligible dirty saved tabs immediately when toggled ON (Win32 `IDM_FILE_AUTO_SAVE` parity).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn toggle_auto_save_active(app: &mut LinuxApp) {
    let enabled = !app.settings.auto_save;
    app.settings.auto_save = enabled;
    let save_failed = !app.benchmark_exit
        && settings_io_gtk::settings_file_path()
            .is_some_and(|p| settings_io_gtk::save_settings_to_path(&p, &app.settings).is_err());
    let suffix = if save_failed {
        " (settings.ini save failed)"
    } else {
        ""
    };
    if enabled && !app.benchmark_exit {
        let _ = autosave_dirty_tabs(app);
    }
    let state = if enabled { "ON" } else { "OFF" };
    set_status_notice(app, &format!("Auto-Save: {state}{suffix}."));
}

unsafe fn scroll_view_to_end(app: &LinuxApp, view: crate::linux::gtk_ffi::GtkWidget) {
    if view.is_null() {
        return;
    }
    let buf = (app.gtk.gtk_text_view_get_buffer)(view);
    if buf.is_null() {
        return;
    }
    let mut end = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_end_iter)(buf, &mut end);
    (app.gtk.gtk_text_buffer_select_range)(buf, &end, &end);
    (app.gtk.gtk_text_view_scroll_to_iter)(view, &mut end, 0.0, 1, 0.0, 1.0);
}

/// Scrolls tab `idx`'s source and reader text views to the bottom edge (used by Follow Tail).
///
/// SAFETY: Caller must pass a valid `&LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn scroll_tab_to_bottom(app: &LinuxApp, idx: usize) {
    let Some(tab) = app.tabs.get(idx) else {
        return;
    };
    scroll_view_to_end(app, tab.src_view);
    scroll_view_to_end(app, tab.rdr_view);
}

/// Invoked after `watch_and_compare_gtk` reloads external disk changes for tab `idx`.
/// Pins the viewport to the bottom only when Follow Tail is enabled on that tab.
///
/// SAFETY: Caller must pass a valid `&LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn on_tab_reloaded(app: &LinuxApp, idx: usize) {
    if app.tabs.get(idx).is_some_and(|t| t.follow_tail) {
        scroll_tab_to_bottom(app, idx);
    }
}

/// Toggles live log-monitoring Follow Tail mode on the active tab (Win32 `IDM_VIEW_FOLLOW_TAIL`
/// / Notepad++ Monitoring parity). Requires the tab to be backed by a file on disk.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn toggle_follow_tail_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if app.tabs[idx].path.is_none() {
        set_status_notice(app, "Save the active tab first to enable Follow Tail.");
        return;
    }
    let enabled = !app.tabs[idx].follow_tail;
    app.tabs[idx].follow_tail = enabled;
    if enabled {
        scroll_tab_to_bottom(app, idx);
    }
    let state = if enabled { "ON" } else { "OFF" };
    set_status_notice(app, &format!("Follow Tail (Live Monitoring): {state}."));
}

/// Periodic 1500ms hook invoked from `watch_and_compare_gtk::on_file_watch_tick`.
/// Flushes quiet conflict-safe Auto-Save when enabled (Follow Tail scrolls only on disk reload).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn on_periodic_tick(app: &mut LinuxApp) {
    if app.settings.auto_save && !app.benchmark_exit {
        let _ = autosave_dirty_tabs(app);
    }
}

/// Launches a fresh independent NoteZero window (`--new-window`, Win32 `IDM_FILE_NEW_WINDOW`).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn open_new_window(app: &mut LinuxApp) {
    let args = build_new_window_args(None, session_io::is_portable_mode());
    match spawn_notezero_window(&args) {
        Ok(()) => set_status_notice(app, "Opened new NoteZero window."),
        Err(msg) => set_status_notice(app, msg),
    }
}

/// Moves a clean, saved active tab into a new NoteZero window and closes it here
/// (Win32 `IDM_FILE_MOVE_TAB_NEW_WINDOW` parity; refuses dirty or sole tabs safely).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn move_tab_to_new_window(app: &mut LinuxApp) {
    if app.tabs.len() <= 1 {
        set_status_notice(app, "Open at least 2 tabs to move one to a new window.");
        return;
    }
    let Some(idx) = app.active_index() else {
        return;
    };
    if app.tabs[idx].is_unsaved() {
        set_status_notice(app, "Save the active tab before moving it to a new window.");
        return;
    }
    let Some(path) = app.tabs[idx].path.clone() else {
        set_status_notice(app, "Save the active tab first to move it to a new window.");
        return;
    };
    let args = build_new_window_args(Some(&path), session_io::is_portable_mode());
    if let Err(msg) = spawn_notezero_window(&args) {
        set_status_notice(app, msg);
        return;
    }
    tab_ops_gtk::record_closed_tab(app, idx);
    large_file_gtk::release_and_remove_tab(app, idx);
    watch_and_compare_gtk::on_tab_closed(app, idx);
    app.last_find_char_offset = None;
    if let Some(next_idx) = app.active_index() {
        app.refresh_reader_and_status(next_idx);
    }
    session_io::mark_session_dirty(app);
    set_status_notice(app, "Moved tab to new NoteZero window.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::settings::{ReaderMode, Settings, ThemeMode};

    #[test]
    fn linux_autosave_tail_window_parity() {
        // 1. Auto-save eligibility rejects clean, read-only, untitled, and OneNote files.
        assert!(!should_autosave_tab(false, false, false, Some("/tmp/a.md")));
        assert!(!should_autosave_tab(true, false, true, Some("/tmp/a.md")));
        assert!(!should_autosave_tab(true, false, false, None));
        assert!(!should_autosave_tab(true, false, false, Some("   ")));
        assert!(!should_autosave_tab(true, false, false, Some("/tmp/n.one")));
        assert!(!should_autosave_tab(
            true,
            false,
            false,
            Some("/tmp/pkg.onepkg")
        ));
        assert!(should_autosave_tab(true, false, false, Some("/tmp/a.md")));
        assert!(should_autosave_tab(false, true, false, Some("/tmp/a.log")));

        // 2. New-window argv uses `--new-window`, preserves `--portable`, separates paths with `--`.
        assert_eq!(build_new_window_args(None, false), vec!["--new-window"]);
        assert_eq!(
            build_new_window_args(None, true),
            vec!["--new-window", "--portable"]
        );
        assert_eq!(
            build_new_window_args(Some("  "), false),
            vec!["--new-window"]
        );
        assert_eq!(
            build_new_window_args(Some("bad\0path.md"), true),
            vec!["--new-window", "--portable"]
        );
        assert_eq!(
            build_new_window_args(Some("-leading-dash.md"), false),
            vec!["--new-window", "--", "-leading-dash.md"]
        );
        assert_eq!(
            build_new_window_args(Some("/tmp/log.txt"), true),
            vec!["--new-window", "--portable", "--", "/tmp/log.txt"]
        );

        // 3. auto_save persists through settings.ini roundtrip without clobbering.
        let mut s = settings_io_gtk::linux_default_settings();
        assert!(!s.auto_save);
        s.auto_save = true;
        let kept = settings_io_gtk::build_updated_settings(
            &s,
            &settings_io_gtk::LinuxSettingsSnapshot {
                theme: ThemeMode::Dark,
                theme_overridden: false,
                mode: ReaderMode::Split,
                zoom_pct: 100,
                word_wrap: true,
                spellcheck_enabled: true,
                mask_secrets: true,
                sync_scroll: true,
            },
        );
        let parsed = Settings::parse_ini(&kept.to_ini());
        assert!(parsed.auto_save);
    }

    #[test]
    fn rule_140_sync_dirty_and_is_unsaved_cover_full_truth_table() {
        use notezero::core::undo::UndoStack;

        // 1. Exhaustive 4-state truth table for Linux is_unsaved semantics.
        for dirty in [false, true] {
            for meta_dirty in [false, true] {
                assert_eq!(
                    is_tab_unsaved(dirty, meta_dirty, false),
                    dirty || meta_dirty,
                    "mismatch for ({dirty}, {meta_dirty})"
                );
            }
        }

        // 2. UndoStack::is_dirty_with_meta (backing LinuxTab::sync_dirty) across all states.
        let mut undo = UndoStack::new("alpha".to_owned());
        assert!(!undo.is_dirty_with_meta(false));
        assert!(undo.is_dirty_with_meta(true));
        undo.record_transition("alpha", "beta".to_owned());
        assert!(undo.is_dirty_with_meta(false));
        assert!(undo.is_dirty_with_meta(true));
        assert_eq!(undo.undo(), Some("alpha"));
        assert!(!undo.is_dirty_with_meta(false));
        assert!(undo.is_dirty_with_meta(true));

        // 3. Redo + mark_saved clears text-dirty while still honoring meta_dirty.
        assert_eq!(undo.redo(), Some("beta"));
        assert!(undo.is_dirty_with_meta(false));
        undo.mark_saved();
        assert!(!undo.is_dirty_with_meta(false));
        assert!(undo.is_dirty_with_meta(true));
    }
}
