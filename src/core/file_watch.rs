//! Pure-Rust external file-change detection state machine (zero `unsafe`).
//!
//! Tracks both modification timestamp (seconds + subsec nanos) and byte size so rapid
//! edits by external AI agents within the same filesystem timestamp tick are still caught.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::encoding::{decode_bytes, decode_bytes_with, encode_bytes, Encoding, LineEnding};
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

/// Decoded on-disk payload for reloading an open tab across Win32 and Linux GTK3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReloadDecoded {
    pub text: String,
    pub encoding: Encoding,
    pub line_ending: LineEnding,
    pub read_only: bool,
}

/// Reads and decodes a file from disk for tab reload, handling OneNote extraction,
/// optional forced encoding, filesystem read-only metadata, and embedded NUL-byte protection.
pub fn read_and_decode_for_reload(
    path: &str,
    force_encoding: Option<Encoding>,
) -> Result<ReloadDecoded, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Reload failed ({path}): {e}"))?;
    let fs_ro = std::fs::metadata(path)
        .map(|m| m.permissions().readonly())
        .unwrap_or(false);
    let (text, encoding, line_ending, mut read_only) =
        match crate::core::onenote::try_extract_onenote(Some(path), &bytes) {
            Some(Ok(md)) => (md, Encoding::Utf8, LineEnding::Lf, true),
            Some(Err(err)) => return Err(format!("Reload failed ({path}): {err}")),
            None => {
                let dec = match force_encoding {
                    Some(enc) => decode_bytes_with(&bytes, enc),
                    None => decode_bytes(&bytes),
                };
                (dec.text, dec.encoding, dec.line_ending, fs_ro)
            }
        };
    if text.as_bytes().contains(&0) {
        read_only = true;
    }
    Ok(ReloadDecoded {
        text,
        encoding,
        line_ending,
        read_only,
    })
}

/// Clamps `cursor_byte` to `text.len()` and walks back to the nearest valid UTF-8
/// character boundary so subsequent `&text[..cursor_byte]` slices can never panic.
#[inline]
pub fn clamp_cursor_to_char_boundary(text: &str, cursor_byte: usize) -> usize {
    crate::core::code_assist::clamp_char_boundary(text, cursor_byte)
}

/// Preserves an active user-toggled read-only lock across external file reloads and Follow Tail.
pub const fn preserve_read_only_on_reload(was_read_only: bool, disk_read_only: bool) -> bool {
    was_read_only || disk_read_only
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

    #[test]
    fn rule_146_core_reload_decode_parity() {
        struct TempReloadGuard {
            dir: std::path::PathBuf,
            ro_restore: Option<(std::path::PathBuf, std::fs::Permissions)>,
        }
        impl Drop for TempReloadGuard {
            fn drop(&mut self) {
                if let Some((ref path, ref perms)) = self.ro_restore {
                    let _ = std::fs::set_permissions(path, perms.clone());
                }
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }

        let tmp =
            std::env::temp_dir().join(format!("nz_core_reload_dec_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let mut guard = TempReloadGuard {
            dir: tmp.clone(),
            ro_restore: None,
        };

        // 1. UTF-8 CRLF file decodes to normalized LF text with detected CRLF & editable.
        let utf8_path = tmp.join("note.txt");
        std::fs::write(&utf8_path, b"line1\r\nline2\r\n").unwrap();
        let dec = read_and_decode_for_reload(utf8_path.to_str().unwrap(), None).unwrap();
        assert_eq!(dec.text, "line1\nline2\n");
        assert_eq!(dec.encoding, Encoding::Utf8);
        assert_eq!(dec.line_ending, LineEnding::Crlf);
        assert!(!dec.read_only);

        // 2. Forced ANSI encoding decodes Windows-1252 bytes accurately.
        let ansi_path = tmp.join("ansi.txt");
        std::fs::write(&ansi_path, b"caf\xE9\n").unwrap();
        let ansi =
            read_and_decode_for_reload(ansi_path.to_str().unwrap(), Some(Encoding::Ansi)).unwrap();
        assert_eq!(ansi.text, "café\n");
        assert_eq!(ansi.encoding, Encoding::Ansi);
        assert_eq!(ansi.line_ending, LineEnding::Lf);
        assert!(!ansi.read_only);

        // 3. Embedded NUL byte forces read-only mode to prevent silent truncation.
        let nul_path = tmp.join("bin.txt");
        std::fs::write(&nul_path, b"abc\0def").unwrap();
        let nul = read_and_decode_for_reload(nul_path.to_str().unwrap(), None).unwrap();
        assert!(nul.read_only);
        assert_eq!(nul.text, "abc\0def");
        assert_eq!(nul.encoding, Encoding::Utf8);

        // 4. Filesystem read-only permission sets ReloadDecoded.read_only = true (RAII-restored on Drop).
        let ro_path = tmp.join("readonly.txt");
        std::fs::write(&ro_path, b"locked\n").unwrap();
        let orig_perms = std::fs::metadata(&ro_path).unwrap().permissions();
        guard.ro_restore = Some((ro_path.clone(), orig_perms.clone()));
        let mut perms = orig_perms;
        perms.set_readonly(true);
        std::fs::set_permissions(&ro_path, perms).unwrap();
        let ro = read_and_decode_for_reload(ro_path.to_str().unwrap(), None).unwrap();
        assert!(ro.read_only);
        assert_eq!(ro.text, "locked\n");

        // 5. Corrupt .one OneNote file surfaces formatted Reload failed error with path.
        let one_path = tmp.join("broken.one");
        std::fs::write(&one_path, b"not-a-valid-onenote-binary").unwrap();
        let one_err = read_and_decode_for_reload(one_path.to_str().unwrap(), None).unwrap_err();
        assert!(one_err.starts_with("Reload failed ("));
        assert!(one_err.contains("broken.one"));

        // 6. Missing file surfaces formatted Reload failed error including the path.
        let missing = tmp.join("does_not_exist.txt");
        let err = read_and_decode_for_reload(missing.to_str().unwrap(), None).unwrap_err();
        assert!(err.starts_with("Reload failed ("));
        assert!(err.contains("does_not_exist.txt"));
    }

    #[test]
    fn rule_147_clamp_cursor_to_char_boundary_parity() {
        // 1. Empty string always clamps to 0.
        assert_eq!(clamp_cursor_to_char_boundary("", 0), 0);
        assert_eq!(clamp_cursor_to_char_boundary("", 10), 0);

        // 2. ASCII in-bounds and past-EOF.
        assert_eq!(clamp_cursor_to_char_boundary("hello", 3), 3);
        assert_eq!(clamp_cursor_to_char_boundary("hello", 99), 5);

        // 3. 2-byte UTF-8 ("café": 'é' occupies bytes 3..5).
        assert_eq!(clamp_cursor_to_char_boundary("café", 4), 3);
        assert_eq!(clamp_cursor_to_char_boundary("café", 5), 5);

        // 4. 3-byte CJK ("日本語": 0..3, 3..6, 6..9).
        assert_eq!(clamp_cursor_to_char_boundary("日本語", 1), 0);
        assert_eq!(clamp_cursor_to_char_boundary("日本語", 2), 0);
        assert_eq!(clamp_cursor_to_char_boundary("日本語", 4), 3);
        assert_eq!(clamp_cursor_to_char_boundary("日本語", 8), 6);
        assert_eq!(clamp_cursor_to_char_boundary("日本語", 9), 9);

        // 5. 4-byte emoji ("a🚀b": 'a'=0, '🚀'=1..5, 'b'=5..6) & extreme usize::MAX offset.
        assert_eq!(clamp_cursor_to_char_boundary("a🚀b", 2), 1);
        assert_eq!(clamp_cursor_to_char_boundary("a🚀b", 3), 1);
        assert_eq!(clamp_cursor_to_char_boundary("a🚀b", 4), 1);
        assert_eq!(clamp_cursor_to_char_boundary("a🚀b", 5), 5);
        assert_eq!(clamp_cursor_to_char_boundary("a🚀b", 100), 6);
        assert_eq!(clamp_cursor_to_char_boundary("a🚀b", usize::MAX), 6);

        // 6. Every clamped offset across all samples must be a valid UTF-8 char boundary.
        for sample in ["", "hello", "café", "日本語", "a🚀b"] {
            for off in [0, 1, 2, 3, 4, 5, 8, 9, 100, usize::MAX] {
                let pos = clamp_cursor_to_char_boundary(sample, off);
                assert!(pos <= sample.len() && sample.is_char_boundary(pos));
            }
        }
    }

    #[test]
    fn qa_250_preserve_read_only_on_reload_truth_table() {
        assert!(!preserve_read_only_on_reload(false, false));
        assert!(preserve_read_only_on_reload(true, false));
        assert!(preserve_read_only_on_reload(false, true));
        assert!(preserve_read_only_on_reload(true, true));
    }
}
