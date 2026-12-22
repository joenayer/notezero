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

/// The disk version one tab's text is based on, plus what the user was already told about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskBaseline {
    stamp: Option<FileStamp>,
    conflict: Option<FileStamp>,
    missing: bool,
    unverified: bool,
}

impl DiskBaseline {
    /// Baseline for text that was just loaded from, or just saved as, the disk version `stamp`.
    pub fn synced(stamp: Option<FileStamp>) -> Self {
        Self {
            stamp,
            ..Self::default()
        }
    }

    /// Baseline for a recovered draft. The session journal does not record which disk version the
    /// draft was based on, so its first save has to ask.
    pub fn recovered_draft(stamp: Option<FileStamp>) -> Self {
        Self {
            stamp,
            unverified: true,
            ..Self::default()
        }
    }

    /// Runs one disk check and remembers what it reports, so each disk change is reported once.
    pub fn poll(&mut self, current: Option<FileStamp>, dirty: bool) -> ExternalChangeAction {
        let action =
            evaluate_external_change(self.stamp, current, dirty, self.conflict, self.missing);
        self.missing = self.stamp.is_some() && current.is_none();
        if let ExternalChangeAction::NotifyConflict(now) = action {
            self.conflict = Some(now);
        } else if current.is_some() && current == self.stamp {
            self.conflict = None;
        }
        action
    }

    /// Records that disk version `now` could not be loaded. Returns `true` the first time only.
    pub fn reload_failed(&mut self, now: FileStamp) -> bool {
        self.conflict.replace(now) != Some(now)
    }

    /// Why writing over the file at `current` needs the user's consent, or `None` when it is safe.
    /// `picked_in_dialog` is `true` when the target came from Save As instead of from the tab.
    pub fn overwrite_warning(
        &self,
        current: Option<FileStamp>,
        picked_in_dialog: bool,
    ) -> Option<&'static str> {
        current?;
        if picked_in_dialog {
            Some("already exists.")
        } else if self.unverified {
            Some("may have changed since this recovered draft was written.")
        } else if current != self.stamp {
            Some("was changed by another program since you opened or last saved it.")
        } else {
            None
        }
    }

    /// Title and status suffix shown while the tab and the disk disagree.
    pub fn badge(&self) -> &'static str {
        if self.missing {
            " [Deleted on disk]"
        } else if self.conflict.is_some() {
            " [Changed on disk]"
        } else {
            ""
        }
    }
}

/// Maps a `char` offset in `old` to the same place in `new`, so the caret and scroll position
/// follow the text when another program inserts or removes lines above them.
pub fn map_char_offset(old: &str, new: &str, offset: usize) -> usize {
    let same = |(a, b): &(char, char)| a == b;
    let prefix = old.chars().zip(new.chars()).take_while(same).count();
    if offset <= prefix {
        return offset;
    }
    let (old_len, new_len) = (old.chars().count(), new.chars().count());
    let suffix = old
        .chars()
        .rev()
        .zip(new.chars().rev())
        .take(old_len.min(new_len) - prefix)
        .take_while(same)
        .count();
    if offset >= old_len - suffix {
        (offset + new_len - old_len).min(new_len)
    } else {
        offset.min(new_len - suffix)
    }
}
