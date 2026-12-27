//! Pure-Rust external file-change detection state machine (zero `unsafe`).
//!
//! Tracks both modification timestamp (seconds + subsec nanos) and byte size so rapid
//! edits by external AI agents within the same filesystem timestamp tick are still caught.

use std::time::{SystemTime, UNIX_EPOCH};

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
}
