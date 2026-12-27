//! Pure-Rust external file-change detection state machine (zero `unsafe`).
//!
//! Tracks both modification timestamp (seconds + subsec nanos) and byte size so rapid
//! edits by external AI agents within the same filesystem timestamp tick are still caught.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::encoding::{encode_bytes, Encoding, LineEnding};
use crate::core::undo::UndoStack;

/// Lightweight snapshot of a file's on-disk identity (mtime + byte size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub mtime_secs: u64,
    pub mtime_nanos: u32,
    pub size: u64,
}

impl FileStamp {
    /// Builds a `FileStamp` from `SystemTime` and byte length.
    pub fn from_system_time(mtime: SystemTime, size: u64) -> Self {
        let dur = mtime.duration_since(UNIX_EPOCH).unwrap_or_default();
        Self {
            mtime_secs: dur.as_secs(),
            mtime_nanos: dur.subsec_nanos(),
            size,
        }
    }

    /// Reads the current on-disk `FileStamp` for `path`, returning `None` if missing or unreadable.
    pub fn read_from_path(path: &str) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime = meta.modified().ok()?;
        Some(Self::from_system_time(mtime, meta.len()))
    }
}

/// Action to take when comparing a tab's last-known `FileStamp` against the current disk state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalChangeAction {
    /// File has not changed (or conflict was already surfaced for this exact disk stamp).
    Unchanged,
    /// File changed on disk and the user has no unsaved edits — safe to auto-reload.
    AutoReload(FileStamp),
    /// File changed on disk while the user has unsaved edits — show non-blocking notice.
    NotifyConflict(FileStamp),
    /// File was deleted or moved on disk.
    FileMissing,
}

/// Evaluates how NoteZero should react to an external disk check for an open file tab.
pub fn evaluate_external_change(
    last_known: Option<FileStamp>,
    current: Option<FileStamp>,
    dirty: bool,
    last_notified_conflict: Option<FileStamp>,
    already_notified_missing: bool,
) -> ExternalChangeAction {
    let Some(known) = last_known else {
        return ExternalChangeAction::Unchanged;
    };
    let Some(now) = current else {
        return if already_notified_missing {
            ExternalChangeAction::Unchanged
        } else {
            ExternalChangeAction::FileMissing
        };
    };
    if known == now {
        return ExternalChangeAction::Unchanged;
    }
    if !dirty {
        return ExternalChangeAction::AutoReload(now);
    }
    if last_notified_conflict == Some(now) {
        return ExternalChangeAction::Unchanged;
    }
    ExternalChangeAction::NotifyConflict(now)
}

/// Derives the display tab title from a saved file path, falling back to `path` when no filename component exists.
pub fn saved_tab_title(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_owned()
}

/// Encodes `text` with `encoding` and `line_ending`, returning `None` if ANSI encoding would
/// replace any Unicode character with `?`. Used by background Auto-Save paths so Unicode text
/// is never silently corrupted.
pub fn encode_lossless_save_bytes(
    text: &str,
    encoding: Encoding,
    line_ending: LineEnding,
) -> Option<Vec<u8>> {
    let (bytes, lossy) = encode_bytes(text, encoding, line_ending);
    if lossy {
        None
    } else {
        Some(bytes)
    }
}

/// Resets a tab's undo stack after reloading text from disk, avoiding multi-MB clones for large files.
pub fn reset_undo_for_reload(undo: &mut UndoStack, text: &str, is_large: bool) {
    if is_large {
        *undo = UndoStack::new_empty();
    } else {
        undo.reset(text.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::find_in_files::is_tab_unsaved;

    #[test]
    fn rule_136_external_change_treats_meta_dirty_as_conflict_not_autoreload() {
        let old_stamp = FileStamp {
            mtime_secs: 100,
            mtime_nanos: 0,
            size: 100,
        };
        let new_stamp = FileStamp {
            mtime_secs: 200,
            mtime_nanos: 0,
            size: 120,
        };

        // Metadata-only dirty tab (dirty=false, meta_dirty=true) must trigger NotifyConflict, never AutoReload.
        assert_eq!(
            evaluate_external_change(
                Some(old_stamp),
                Some(new_stamp),
                is_tab_unsaved(false, true, false),
                None,
                false,
            ),
            ExternalChangeAction::NotifyConflict(new_stamp)
        );

        // Clean tab (dirty=false, meta_dirty=false, editor_dirty=false) auto-reloads cleanly.
        assert_eq!(
            evaluate_external_change(
                Some(old_stamp),
                Some(new_stamp),
                is_tab_unsaved(false, false, false),
                None,
                false,
            ),
            ExternalChangeAction::AutoReload(new_stamp)
        );
    }

    #[test]
    fn rule_144_core_save_reload_helpers_parity() {
        // 1. saved_tab_title derives filename cleanly and falls back on root/empty paths.
        assert_eq!(saved_tab_title("/tmp/notes/readme.md"), "readme.md");
        assert_eq!(saved_tab_title("/tmp/notes/readme.md/"), "readme.md");
        assert_eq!(saved_tab_title("plain.txt"), "plain.txt");
        assert_eq!(saved_tab_title("/"), "/");
        assert_eq!(saved_tab_title(""), "");

        // 2. encode_lossless_save_bytes preserves lossless UTF-8/ANSI + EOL and rejects lossy ANSI.
        assert_eq!(
            encode_lossless_save_bytes("a\nb", Encoding::Utf8, LineEnding::Crlf),
            Some(b"a\r\nb".to_vec())
        );
        assert_eq!(
            encode_lossless_save_bytes("café\n", Encoding::Ansi, LineEnding::Lf),
            Some(vec![b'c', b'a', b'f', 0xE9, b'\n'])
        );
        assert_eq!(
            encode_lossless_save_bytes("日本語 🚀", Encoding::Ansi, LineEnding::Lf),
            None
        );
        assert_eq!(
            encode_lossless_save_bytes("日本語 🚀", Encoding::Utf8, LineEnding::Lf),
            Some("日本語 🚀".as_bytes().to_vec())
        );

        // 3. reset_undo_for_reload resets small buffers to clean saved state and empties large buffers.
        let mut undo = UndoStack::new("initial".to_owned());
        let _ = undo.push("edited".to_owned());
        assert!(!undo.is_at_saved());
        reset_undo_for_reload(&mut undo, "reloaded", false);
        assert!(undo.is_at_saved());
        assert!(!undo.can_undo());
        assert!(!undo.can_redo());
        assert!(!undo.is_empty());
        let _ = undo.push("after_reload".to_owned());
        assert_eq!(undo.undo(), Some("reloaded"));

        reset_undo_for_reload(&mut undo, "large_reloaded", true);
        assert!(undo.is_empty());
        assert!(!undo.can_undo());
        assert!(!undo.can_redo());
    }
}
