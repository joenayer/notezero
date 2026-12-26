//! Linux GTK 3 View Chrome Toggles (Line Numbers Gutter, Status Bar), Select All,
//! Tab Navigation, and Open Containing Folder for Win32 / Notepad++ / Typora parity.
//!
//! Pure-Linux implementation (`0 B` Win64 PE delta) honoring `settings.show_line_numbers`
//! and `settings.status_bar` across startup, new tabs, and live Command Palette toggles.

use std::ffi::c_int;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use notezero::core::settings::ReaderMode;

use crate::linux::gtk_ffi::{GtkTextIter, GtkWidget, SuppressChangeGuard};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::{
    reader_search_gtk, search_badge_gtk, settings_io_gtk, status_inspector_gtk, tab_ops_gtk,
    watch_and_compare_gtk, LinuxApp,
};

/// Resolves and canonicalizes the containing folder for a saved file path, ensuring the
/// target exists, is an absolute directory, and cannot be misinterpreted as a CLI flag.
pub(crate) fn resolve_containing_folder(path: &str) -> Result<PathBuf, &'static str> {
    if path.trim().is_empty() {
        return Err("Save the active tab first to open its folder.");
    }
    let parent = match Path::new(path).parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        Some(_) => Path::new("."),
        None => return Err("Unable to resolve containing folder."),
    };
    let canon =
        std::fs::canonicalize(parent).map_err(|_| "Containing folder not found on disk.")?;
    if !canon.is_dir() || !canon.is_absolute() {
        return Err("Containing path is not an accessible directory.");
    }
    let raw = canon.as_os_str().as_bytes();
    if raw.starts_with(b"-") || raw.contains(&0) {
        return Err("Refusing to open unsafe folder path.");
    }
    Ok(canon)
}

/// Applies `app.settings.show_line_numbers` to a single tab's gutter widget.
///
/// SAFETY: Caller must pass a valid `&LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn apply_tab_gutter_visibility(app: &LinuxApp, gutter_area: GtkWidget) {
    if !gutter_area.is_null() {
        (app.gtk.gtk_widget_set_visible)(gutter_area, c_int::from(app.settings.show_line_numbers));
    }
}

/// Applies `app.settings.show_line_numbers` across all open tabs and `app.settings.status_bar`
/// to the main status bar widget.
///
/// SAFETY: Caller must pass a valid `&LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn apply_chrome_visibility(app: &LinuxApp) {
    let show_gutter = c_int::from(app.settings.show_line_numbers);
    for tab in &app.tabs {
        if !tab.gutter_area.is_null() {
            (app.gtk.gtk_widget_set_visible)(tab.gutter_area, show_gutter);
        }
    }
    if !app.status_label.is_null() {
        (app.gtk.gtk_widget_set_visible)(app.status_label, c_int::from(app.settings.status_bar));
    }
}

unsafe fn persist_and_notify(app: &mut LinuxApp, label: &str, enabled: bool) {
    let save_failed = !app.benchmark_exit
        && settings_io_gtk::settings_file_path()
            .is_some_and(|p| settings_io_gtk::save_settings_to_path(&p, &app.settings).is_err());
    let suffix = if save_failed {
        " (settings.ini save failed)"
    } else {
        ""
    };
    let state = if enabled { "ON" } else { "OFF" };
    set_status_notice(app, &format!("{label}: {state}{suffix}."));
}

/// Toggles the line-numbers / fold gutter visibility across all open tabs and persists
/// `show_line_numbers` to `settings.ini` (Win32 `IDM_VIEW_LINE_NUMBERS` parity).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn toggle_line_numbers_active(app: &mut LinuxApp) {
    let enabled = !app.settings.show_line_numbers;
    app.settings.show_line_numbers = enabled;
    apply_chrome_visibility(app);
    persist_and_notify(app, "Line Numbers Gutter", enabled);
}

/// Toggles the bottom status bar visibility and persists `status_bar` to `settings.ini`
/// (Win32 `IDM_VIEW_STATUS_BAR` parity).
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn toggle_status_bar_active(app: &mut LinuxApp) {
    let enabled = !app.settings.status_bar;
    app.settings.status_bar = enabled;
    apply_chrome_visibility(app);
    persist_and_notify(app, "Status Bar", enabled);
}

/// Selects all text in the active tab's primary text view (`rdr_view` in Reader-only mode,
/// `src_view` in Source/Split mode) — Win32 `IDM_EDIT_SELECT_ALL` (`Ctrl+A`) parity.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn select_all_active_tab(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let view = if app.mode == ReaderMode::Reader {
        app.tabs[idx].rdr_view
    } else {
        app.tabs[idx].src_view
    };
    if view.is_null() {
        return;
    }
    let buf = (app.gtk.gtk_text_view_get_buffer)(view);
    if buf.is_null() {
        return;
    }
    let mut start = GtkTextIter::zeroed();
    let mut end = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_start_iter)(buf, &mut start);
    (app.gtk.gtk_text_buffer_get_end_iter)(buf, &mut end);
    (app.gtk.gtk_text_buffer_select_range)(buf, &start, &end);
    (app.gtk.gtk_widget_grab_focus)(view);
}

/// Switches to the next (`forward == true`) or previous (`forward == false`) tab via
/// Command Palette (Win32 `IDM_VIEW_NEXT_TAB` / `IDM_VIEW_PREV_TAB` parity).
///
/// Guards `gtk_notebook_set_current_page` with `SuppressChangeGuard` so synchronous
/// `"switch-page"` callbacks cannot alias `&mut LinuxApp`, then runs post-switch sync.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn cycle_tab_palette(app: &mut LinuxApp, forward: bool) {
    if app.notebook.is_null() {
        return;
    }
    let Some(cur) = app.active_index() else {
        return;
    };
    let delta = if forward { 1 } else { -1 };
    let Some(next) = tab_ops_gtk::next_tab_index(cur, delta, app.tabs.len()) else {
        return;
    };
    if next == cur {
        return;
    }
    let Ok(page) = c_int::try_from(next) else {
        return;
    };
    {
        let _suppress = SuppressChangeGuard::enter();
        (app.gtk.gtk_notebook_set_current_page)(app.notebook, page);
    }
    app.last_find_char_offset = None;
    reader_search_gtk::clear_reader_find_highlights(app, next);
    if let Some(tab) = app.tabs.get_mut(next) {
        tab.sync_scroll_guard.reset();
    }
    status_inspector_gtk::clear_transient_status_notice(app, next);
    watch_and_compare_gtk::check_tab_external_change(app, next);
    app.refresh_reader_and_status(next);
    search_badge_gtk::refresh_find_badge_for_tab(app, next);
    tab_ops_gtk::focus_tab_pane(app, next);
}

/// Opens the active tab's containing directory in the desktop file manager via `xdg-open`
/// (Win32 `IDM_FILE_OPEN_FOLDER` parity), reaping the spawned child process asynchronously.
///
/// SAFETY: Caller must pass a valid `&mut LinuxApp` with initialized GTK FFI pointers.
pub(crate) unsafe fn open_containing_folder_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    let Some(path) = app.tabs[idx].path.clone() else {
        set_status_notice(app, "Save the active tab first to open its folder.");
        return;
    };
    let folder = match resolve_containing_folder(&path) {
        Ok(dir) => dir,
        Err(msg) => {
            set_status_notice(app, msg);
            return;
        }
    };
    // Omit `--` because `xdg-open` rejects it on some desktops (Issue #149); `folder` is
    // canonicalized, absolute, and verified via raw bytes not to begin with `-` or contain NUL.
    match Command::new("xdg-open")
        .arg(&folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            let _ = std::thread::spawn(move || {
                let _ = child.wait();
            });
            set_status_notice(app, &format!("Opened folder: {}", folder.display()));
        }
        Err(_) => set_status_notice(app, "Failed to open containing folder via xdg-open."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::settings::{Settings, ThemeMode};

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn linux_view_chrome_and_containing_folder_parity() {
        // 1. Containing folder resolution rejects empty/missing paths, handles bare relative
        //    filenames (parent == "" -> "."), and resolves real files on disk.
        assert!(resolve_containing_folder("").is_err());
        assert!(resolve_containing_folder("   ").is_err());
        assert!(resolve_containing_folder("/nonexistent_nz_dir_115/file.md").is_err());

        let rel_resolved = resolve_containing_folder("bare_relative_note.md").unwrap();
        assert!(rel_resolved.is_dir());
        assert!(rel_resolved.is_absolute());
        assert_eq!(rel_resolved, std::fs::canonicalize(".").unwrap());

        let tmp = TempDirGuard(
            std::env::temp_dir().join(format!("nz_view_chrome_test_{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&tmp.0);
        std::fs::create_dir_all(&tmp.0).unwrap();
        let file = tmp.0.join("sample.md");
        std::fs::write(&file, b"# hello").unwrap();

        let resolved = resolve_containing_folder(&file.to_string_lossy()).unwrap();
        assert!(resolved.is_dir());
        assert!(resolved.is_absolute());
        assert_eq!(resolved, std::fs::canonicalize(&tmp.0).unwrap());

        // 2. show_line_numbers & status_bar default true and survive settings INI roundtrip.
        let mut s = settings_io_gtk::linux_default_settings();
        assert!(s.show_line_numbers);
        assert!(s.status_bar);
        s.show_line_numbers = false;
        s.status_bar = false;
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
        assert!(!parsed.show_line_numbers);
        assert!(!parsed.status_bar);
    }
}
