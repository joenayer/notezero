//! Crash-proof `NZS1` binary session persistence & restore for Linux GTK 3.
//!
//! Stores open tabs, unsaved drafts, and caret byte offsets in
//! `$XDG_CONFIG_HOME/notezero/session.nzs1` (fallback `$HOME/.config/notezero/session.nzs1`,
//! or next to the executable when `notezero.portable` is present) using atomic
//! temp-file + `sync_all` + `rename` writes.

use std::ffi::c_int;
use std::io::Write;
use std::path::{Path, PathBuf};

use notezero::core::encoding::decode_bytes;
use notezero::core::session::{
    deserialize_session, serialize_session, SessionSnapshot, SessionTab, MAX_DRAFT_BYTES,
};

use crate::linux::actions::{byte_to_char, char_to_byte};
use crate::linux::gtk_ffi::{cstr, GtkTextIter};
use crate::linux::LinuxApp;

/// Resolves the Linux session file path (`$XDG_CONFIG_HOME/notezero/session.nzs1`).
pub(crate) fn session_file_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("notezero.portable").exists() {
                let sessions = dir.join("sessions");
                let _ = std::fs::create_dir_all(&sessions);
                return Some(sessions.join("session.nzs1"));
            }
        }
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let dir = base.join("notezero");
    let _ = std::fs::create_dir_all(&dir);
    Some(dir.join("session.nzs1"))
}

/// Atomically writes `bytes` to `path` via an exclusively created (`O_CREAT|O_EXCL`)
/// sibling temp file, `sync_all`, and `rename`, cleaning up on error.
fn atomic_write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for attempt in 0u32..32 {
        let tmp = parent.join(format!("session.nzs1.tmp.{pid}.{nanos}.{attempt}"));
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

/// Saves the current Linux tabs and caret offsets into the `NZS1` session journal.
pub(crate) unsafe fn save_session_journal(app: &LinuxApp) {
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
            let text = app.gtk.read_buffer(src_buf);
            let mark = (app.gtk.gtk_text_buffer_get_insert)(src_buf);
            let mut it = GtkTextIter::zeroed();
            (app.gtk.gtk_text_buffer_get_iter_at_mark)(src_buf, &mut it, mark);
            let char_off = (app.gtk.gtk_text_iter_get_offset)(&it).max(0) as usize;
            let cursor_byte = char_to_byte(&text, char_off);
            let need_draft = (t.dirty || t.path.is_none()) && text.len() <= MAX_DRAFT_BYTES;
            SessionTab {
                path: t.path.clone(),
                title: t.title.clone(),
                encoding: t.encoding,
                line_ending: t.line_ending,
                dirty: t.dirty,
                cursor_byte,
                scroll_y: 0,
                draft_text: if need_draft && (!text.is_empty() || t.dirty) {
                    Some(text)
                } else {
                    None
                },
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
        let (text, enc, eol, dirty) = if let Some(draft) = st.draft_text {
            if st.dirty {
                recovered_drafts += 1;
            }
            (draft, st.encoding, st.line_ending, st.dirty)
        } else if let Some(ref file_path) = st.path {
            let Ok(disk_bytes) = std::fs::read(file_path) else {
                continue;
            };
            let dec = decode_bytes(&disk_bytes);
            (dec.text, dec.encoding, dec.line_ending, false)
        } else {
            continue;
        };

        app.add_tab(st.path, &text, enc, eol);
        if let Some(tab) = app.tabs.last_mut() {
            tab.dirty = dirty;
            if st.cursor_byte > 0 {
                let char_off = byte_to_char(&text, st.cursor_byte) as c_int;
                let src_buf = (app.gtk.gtk_text_view_get_buffer)(tab.src_view);
                let mut it = GtkTextIter::zeroed();
                (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut it, char_off);
                (app.gtk.gtk_text_buffer_select_range)(src_buf, &it, &it);
            }
        }
        restored_count += 1;
    }

    if restored_count == 0 {
        return false;
    }
    let active = snapshot.active_index.min(app.tabs.len() - 1);
    (app.gtk.gtk_notebook_set_current_page)(app.notebook, active as c_int);
    app.refresh_reader_and_status(active);
    if recovered_drafts > 0 {
        let msg = cstr(&format!(
            "Restored {restored_count} tab(s) ({recovered_drafts} unsaved draft(s))"
        ));
        (app.gtk.gtk_label_set_text)(app.status_label, msg.as_ptr());
    }
    true
}
