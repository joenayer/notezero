//! Crash-proof `NZS1` binary session persistence & restore for Linux GTK 3.
//!
//! Stores open tabs, unsaved drafts, and caret byte offsets in
//! `$XDG_CONFIG_HOME/notezero/session.nzs1` (fallback `$HOME/.config/notezero/session.nzs1`,
//! or next to the executable when `notezero.portable` is present) using atomic
//! temp-file + `sync_all` + `rename` writes.

use std::ffi::c_int;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use notezero::core::find_in_files::is_tab_unsaved;
use notezero::core::session::{
    deserialize_session, serialize_session, RecoveryScheduler, SessionSnapshot, SessionTab,
    DEFAULT_RECOVERY_DEBOUNCE_MS, MAX_DRAFT_BYTES,
};

use crate::linux::actions::{byte_to_char, char_to_byte};
use crate::linux::gtk_ffi::{cstr, GPointer, GtkTextIter};
use crate::linux::LinuxApp;

/// Poll interval (ms) for the on-demand GLib crash-recovery timer (matches Win32's 250 ms).
pub(crate) const RECOVERY_POLL_MS: u32 = 250;

/// Debounced crash-recovery scheduler and GLib timeout handle for Linux GTK 3.
pub(crate) struct LinuxRecoveryState {
    scheduler: RecoveryScheduler,
    epoch: Instant,
    source_id: u32,
}

impl LinuxRecoveryState {
    pub(crate) fn new() -> Self {
        Self {
            scheduler: RecoveryScheduler::new(),
            epoch: Instant::now(),
            source_id: 0,
        }
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis().min(u64::MAX as u128) as u64
    }

    /// Marks session state dirty at `now_ms` and returns `true` when a GLib timeout source
    /// must be armed (`source_id == 0`).
    pub(crate) fn mark_dirty_at(&mut self, now_ms: u64) -> bool {
        self.scheduler.mark_dirty(now_ms);
        self.source_id == 0
    }

    /// Evaluates one recovery timer tick at `now_ms`.
    /// Returns `(should_flush, keep_timer_armed)`.
    pub(crate) fn poll_tick_at(&mut self, now_ms: u64) -> (bool, bool) {
        if !self.scheduler.is_dirty() {
            self.source_id = 0;
            return (false, false);
        }
        if self
            .scheduler
            .should_flush(now_ms, DEFAULT_RECOVERY_DEBOUNCE_MS)
        {
            self.scheduler.mark_flushed(now_ms);
            self.source_id = 0;
            return (true, false);
        }
        (false, true)
    }

    /// Marks state clean and returns any active GLib `source_id` to remove via `g_source_remove`.
    pub(crate) fn disarm_at(&mut self, now_ms: u64) -> u32 {
        self.scheduler.mark_flushed(now_ms);
        let id = self.source_id;
        self.source_id = 0;
        id
    }

    pub(crate) fn set_source_id(&mut self, id: u32) {
        self.source_id = id;
    }

    #[cfg(test)]
    pub(crate) fn source_id(&self) -> u32 {
        self.source_id
    }

    #[cfg(test)]
    pub(crate) fn is_dirty(&self) -> bool {
        self.scheduler.is_dirty()
    }
}

/// Marks the Linux session state dirty and arms the on-demand debounced GLib timeout if idle.
pub(crate) unsafe fn mark_session_dirty(app: &mut LinuxApp) {
    if app.benchmark_exit {
        return;
    }
    let now = app.recovery.now_ms();
    if app.recovery.mark_dirty_at(now) {
        let app_ptr: GPointer = (app as *mut LinuxApp).cast();
        let id = (app.gtk.g_timeout_add)(RECOVERY_POLL_MS, on_recovery_timer, app_ptr);
        app.recovery.set_source_id(id);
    }
}

/// GLib timeout callback that flushes `session.nzs1` once `DEFAULT_RECOVERY_DEBOUNCE_MS`
/// elapses and auto-disarms (`return 0`) so idle sessions incur zero timer wakeups or disk writes.
pub(crate) unsafe extern "C" fn on_recovery_timer(data: GPointer) -> c_int {
    if data.is_null() {
        return 0;
    }
    let app = &mut *(data as *mut LinuxApp);
    if app.benchmark_exit {
        let now = app.recovery.now_ms();
        let _ = app.recovery.disarm_at(now);
        return 0;
    }
    let now = app.recovery.now_ms();
    let (should_flush, keep_armed) = app.recovery.poll_tick_at(now);
    if should_flush {
        save_session_journal(app);
    }
    c_int::from(keep_armed)
}

/// Disarms any active GLib crash-recovery timeout source cleanly (safe to call repeatedly).
pub(crate) unsafe fn cancel_recovery_timer(app: &mut LinuxApp) {
    let now = app.recovery.now_ms();
    let id = app.recovery.disarm_at(now);
    if id != 0 {
        (app.gtk.g_source_remove)(id);
    }
}

static PORTABLE_MODE: AtomicBool = AtomicBool::new(false);

/// Enables portable mode (`--portable`) so Linux session state stays beside the executable.
pub(crate) fn set_portable_mode(enabled: bool) {
    PORTABLE_MODE.store(enabled, Ordering::Relaxed);
}

/// Returns `true` when portable mode (`--portable`) was enabled for this Linux process.
pub(crate) fn is_portable_mode() -> bool {
    PORTABLE_MODE.load(Ordering::Relaxed)
}

/// Pure-Rust session path resolver (unit-testable without mutating process env):
/// returns `<exe_dir>/session.nzs1` when `--portable` or a `portable.txt`/`notezero.portable`
/// marker is present beside the executable; otherwise `$XDG_CONFIG_HOME/notezero/session.nzs1`.
pub(crate) fn resolve_session_file_path(
    portable_flag: bool,
    exe_dir: Option<&Path>,
    xdg_config_home: Option<&Path>,
    home_dir: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        if portable_flag
            || dir.join("notezero.portable").exists()
            || dir.join("portable.txt").exists()
        {
            return Some(dir.join("session.nzs1"));
        }
    }
    let base = xdg_config_home
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(|| home_dir.map(|h| h.join(".config")))?;
    Some(base.join("notezero").join("session.nzs1"))
}

/// Resolves the Linux session file path (`<exe_dir>/session.nzs1` in portable mode,
/// otherwise `$XDG_CONFIG_HOME/notezero/session.nzs1`).
pub(crate) fn session_file_path() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = resolve_session_file_path(
        PORTABLE_MODE.load(Ordering::Relaxed),
        exe_dir.as_deref(),
        xdg.as_deref(),
        home.as_deref(),
    )?;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    Some(path)
}

/// Atomically writes `bytes` to `path` via an exclusively created (`O_CREAT|O_EXCL`)
/// sibling temp file, `sync_all`, and `rename`, cleaning up on error.
pub(crate) fn atomic_write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let existing_perms = notezero::core::mcp_jail::ensure_writable_target(path)?;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for attempt in 0u32..32 {
        let tmp = parent.join(format!(".notezero.tmp.{pid}.{nanos}.{attempt}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut f) => {
                if let Err(e) = f.write_all(bytes).and_then(|()| f.sync_all()) {
                    drop(f);
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
                drop(f);
                if let Some(perms) = existing_perms {
                    let _ = std::fs::set_permissions(&tmp, perms);
                }
                if let Err(e) = std::fs::rename(&tmp, path) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e);
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "failed to allocate unique session temp file",
    ))
}

/// Saves the current Linux tabs and caret offsets into the `NZS1` session journal,
/// disarming any pending debounced recovery timer first.
pub(crate) unsafe fn save_session_journal(app: &mut LinuxApp) {
    cancel_recovery_timer(app);
    if app.benchmark_exit {
        return;
    }
    let Some(path) = session_file_path() else {
        return;
    };
    let tabs: Vec<SessionTab> = app
        .tabs
        .iter()
        .map(|t| {
            let src_buf = (app.gtk.gtk_text_view_get_buffer)(t.src_view);
            let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
            let mut it = GtkTextIter::zeroed();
            (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut it, mark);
            let char_off = (app.gtk.gtk_text_iter_get_offset)(&it).max(0) as usize;
            let dirty = is_tab_unsaved(t.dirty, t.meta_dirty, false);
            let is_large = crate::linux::large_file_gtk::is_large_file(t.stats.bytes);
            let skip_full_copy =
                t.stats.bytes > MAX_DRAFT_BYTES || (is_large && !dirty && t.path.is_some());
            let (cursor_byte, draft_text) = if skip_full_copy {
                (char_off, None)
            } else {
                let text = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, t);
                let cb = char_to_byte(&text, char_off);
                let need_draft = (dirty || t.path.is_none()) && text.len() <= MAX_DRAFT_BYTES;
                let draft = if need_draft && (!text.is_empty() || dirty) {
                    Some(text)
                } else {
                    None
                };
                (cb, draft)
            };
            SessionTab {
                path: t.path.clone(),
                title: t.title.clone(),
                encoding: t.encoding,
                line_ending: t.line_ending,
                dirty,
                cursor_byte,
                scroll_y: 0,
                draft_text,
            }
        })
        .collect();

    let only_empty_untitled =
        tabs.len() == 1 && tabs[0].path.is_none() && !tabs[0].dirty && tabs[0].draft_text.is_none();
    if only_empty_untitled {
        let _ = std::fs::remove_file(&path);
        return;
    }

    let snapshot = SessionSnapshot {
        active_index: app.active_index().unwrap_or(0),
        tabs,
    };
    let bytes = serialize_session(&snapshot);
    let _ = atomic_write_file(&path, &bytes);
}

/// Restores tabs, unsaved drafts, and caret positions from `session.nzs1`.
/// Returns `true` if at least one tab was restored.
pub(crate) unsafe fn restore_session_tabs(app: &mut LinuxApp) -> bool {
    if app.benchmark_exit {
        return false;
    }
    let Some(path) = session_file_path() else {
        return false;
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let Ok(snapshot) = deserialize_session(&bytes) else {
        return false;
    };
    if snapshot.tabs.is_empty() {
        return false;
    }

    let mut restored_count = 0usize;
    let mut recovered_drafts = 0usize;

    for st in snapshot.tabs {
        let (text, enc, eol, stats, dirty) = if let Some(draft) = st.draft_text {
            if st.dirty {
                recovered_drafts += 1;
            }
            let stats = notezero::core::encoding::compute_stats(&draft);
            (draft, st.encoding, st.line_ending, stats, st.dirty)
        } else if let Some(ref file_path) = st.path {
            let Ok(disk_bytes) = std::fs::read(file_path) else {
                continue;
            };
            let (text, enc, eol, stats) =
                crate::linux::large_file_gtk::fast_decode_owned(disk_bytes, None);
            (text, enc, eol, stats, false)
        } else {
            continue;
        };

        let was_large = crate::linux::large_file_gtk::is_large_file(stats.bytes);
        app.add_tab_with_stats(st.path, &text, enc, eol, Some(stats));
        if let Some(tab) = app.tabs.last_mut() {
            tab.dirty = dirty;
            if dirty {
                tab.undo.clear_saved();
                let tab_lbl = cstr(&format_tab_label(&tab.title, true));
                (app.gtk.gtk_notebook_set_tab_label_text)(
                    app.notebook,
                    tab.page_root,
                    tab_lbl.as_ptr(),
                );
            }
            if st.cursor_byte > 0 {
                let char_off = byte_to_char(&text, st.cursor_byte) as c_int;
                let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
                let mut it = GtkTextIter::zeroed();
                (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut it, char_off);
                (app.gtk.gtk_text_buffer_select_range)(src_buf, &it, &it);
            }
        }
        drop(text);
        if was_large {
            crate::linux::large_file_gtk::release_heap_to_os();
        }
        restored_count += 1;
    }

    if restored_count == 0 {
        return false;
    }
    let active = snapshot.active_index.min(app.tabs.len() - 1);
    (app.gtk.gtk_notebook_set_current_page)(app.notebook, active as c_int);
    app.refresh_reader_and_status(active);
    cancel_recovery_timer(app);
    if recovered_drafts > 0 {
        let msg = cstr(&format!(
            "Restored {restored_count} tab(s) ({recovered_drafts} unsaved draft(s))"
        ));
        (app.gtk.gtk_label_set_text)(app.status_label, msg.as_ptr());
    }
    true
}

/// Formats a `GtkNotebook` tab label with the leading `*` dirty marker when unsaved.
pub(crate) fn format_tab_label(title: &str, dirty: bool) -> String {
    if dirty {
        format!("*{title}")
    } else {
        title.to_owned()
    }
}

/// Opens a GTK 3 file chooser dialog (Open, Save, or Select Folder) and returns the chosen path.
pub(crate) unsafe fn choose_file(
    app: &LinuxApp,
    action: std::ffi::c_int,
    title: &str,
) -> Option<String> {
    use crate::linux::gtk_ffi::{
        cstr, GTK_FILE_CHOOSER_ACTION_SAVE, GTK_RESPONSE_ACCEPT, GTK_RESPONSE_CANCEL,
    };
    let t = cstr(title);
    let cancel = cstr("Cancel");
    let accept = cstr(if action == GTK_FILE_CHOOSER_ACTION_SAVE {
        "Save"
    } else {
        "Open"
    });
    let dlg = (app.gtk.gtk_file_chooser_dialog_new)(
        t.as_ptr(),
        app.window,
        action,
        cancel.as_ptr(),
        GTK_RESPONSE_CANCEL,
        accept.as_ptr(),
        GTK_RESPONSE_ACCEPT,
        std::ptr::null(),
    );
    let resp = (app.gtk.gtk_dialog_run)(dlg);
    let chosen = if resp == GTK_RESPONSE_ACCEPT {
        let raw = (app.gtk.gtk_file_chooser_get_filename)(dlg);
        if raw.is_null() {
            None
        } else {
            let s = std::ffi::CStr::from_ptr(raw).to_string_lossy().into_owned();
            (app.gtk.g_free)(raw.cast());
            Some(s)
        }
    } else {
        None
    };
    (app.gtk.gtk_widget_destroy)(dlg);
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_flag_and_marker_files_resolve_session_beside_executable() {
        let base =
            std::env::temp_dir().join(format!("notezero_portable_test_{}", std::process::id()));
        let exe_dir = base.join("bin_dir");
        let xdg_dir = base.join("xdg_cfg");
        let home_dir = base.join("home_dir");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&exe_dir).expect("create exe dir");

        // 1. Explicit --portable flag resolves beside executable without touching XDG.
        let p_flag =
            resolve_session_file_path(true, Some(&exe_dir), Some(&xdg_dir), Some(&home_dir));
        assert_eq!(p_flag, Some(exe_dir.join("session.nzs1")));
        assert!(!xdg_dir.exists());

        // 2. Without --portable or marker, falls back to $XDG_CONFIG_HOME/notezero/session.nzs1.
        let p_xdg =
            resolve_session_file_path(false, Some(&exe_dir), Some(&xdg_dir), Some(&home_dir));
        assert_eq!(p_xdg, Some(xdg_dir.join("notezero").join("session.nzs1")));

        // 3. notezero.portable marker beside executable activates portable mode automatically.
        std::fs::write(exe_dir.join("notezero.portable"), b"").expect("write marker");
        let p_marker =
            resolve_session_file_path(false, Some(&exe_dir), Some(&xdg_dir), Some(&home_dir));
        assert_eq!(p_marker, Some(exe_dir.join("session.nzs1")));

        // 4. portable.txt marker also activates portable mode automatically.
        let _ = std::fs::remove_file(exe_dir.join("notezero.portable"));
        std::fs::write(exe_dir.join("portable.txt"), b"").expect("write portable.txt");
        let p_txt =
            resolve_session_file_path(false, Some(&exe_dir), Some(&xdg_dir), Some(&home_dir));
        assert_eq!(p_txt, Some(exe_dir.join("session.nzs1")));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn issue_92_linux_recovery_state_debounces_flushes_and_disarms_cleanly() {
        let mut state = LinuxRecoveryState::new();
        assert!(!state.is_dirty());
        assert_eq!(state.source_id(), 0);
        // Idle poll never flushes and keeps timer disarmed.
        assert_eq!(state.poll_tick_at(1_000), (false, false));

        // First edit marks dirty and requests arming a GLib timeout source.
        assert!(state.mark_dirty_at(1_000));
        state.set_source_id(42);
        assert!(state.is_dirty());
        assert_eq!(state.source_id(), 42);

        // Subsequent edits while armed do NOT arm a duplicate GLib timeout.
        assert!(!state.mark_dirty_at(1_200));
        assert_eq!(state.source_id(), 42);

        // Before 500 ms debounce elapses, tick does not flush and keeps timer armed.
        assert_eq!(state.poll_tick_at(1_250), (false, true));
        assert!(state.is_dirty());
        assert_eq!(state.source_id(), 42);

        // At 500 ms elapsed since first dirty edit, tick flushes once and auto-disarms.
        assert_eq!(
            state.poll_tick_at(1_000 + DEFAULT_RECOVERY_DEBOUNCE_MS),
            (true, false)
        );
        assert!(!state.is_dirty());
        assert_eq!(state.source_id(), 0);

        // After flush, a new edit re-arms cleanly, and disarm_at returns the source_id once.
        assert!(state.mark_dirty_at(2_000));
        state.set_source_id(99);
        assert_eq!(state.disarm_at(2_100), 99);
        assert!(!state.is_dirty());
        assert_eq!(state.source_id(), 0);
        assert_eq!(state.disarm_at(2_200), 0);
    }

    #[test]
    fn issue_155_format_tab_label_prefixes_dirty_tabs_and_preserves_clean() {
        assert_eq!(format_tab_label("mc_unicode.txt", false), "mc_unicode.txt");
        assert_eq!(format_tab_label("md_table2.md", true), "*md_table2.md");
        assert_eq!(format_tab_label("utf16_crlf.txt", false), "utf16_crlf.txt");
        assert_eq!(format_tab_label("Untitled", true), "*Untitled");
        assert_eq!(format_tab_label("Untitled", false), "Untitled");
    }

    #[test]
    fn rule_137_meta_dirty_formats_dirty_tab_label_and_marks_unsaved() {
        let meta_only = notezero::core::find_in_files::is_tab_unsaved(false, true, false);
        let clean = notezero::core::find_in_files::is_tab_unsaved(false, false, false);
        assert!(meta_only);
        assert!(!clean);
        assert_eq!(format_tab_label("notes.txt", meta_only), "*notes.txt");
        assert_eq!(format_tab_label("notes.txt", clean), "notes.txt");
    }
}
