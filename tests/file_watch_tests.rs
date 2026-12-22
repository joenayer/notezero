//! External-change guard: when an open tab reloads, when the user is told, and when a save
//! has to ask first. Runs against real files, so every platform exercises real `FileStamp`s.

use std::path::{Path, PathBuf};

use notezero::core::file_watch::{map_char_offset, DiskBaseline, ExternalChangeAction, FileStamp};

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str, text: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("nz_file_watch_{}_{name}", std::process::id()));
        std::fs::write(&path, text).expect("write temp file");
        Self(path)
    }

    fn stamp(&self) -> Option<FileStamp> {
        stamp_of(&self.0)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn stamp_of(path: &Path) -> Option<FileStamp> {
    FileStamp::read_from_path(path.to_str().expect("utf8 temp path"))
}

#[test]
fn issue_100_clean_tab_reloads_and_dirty_tab_is_told_once_per_change() {
    let file = TempFile::new("reload.md", "v1");
    let mut clean = DiskBaseline::synced(file.stamp());
    let mut dirty = clean;
    assert_eq!(
        clean.poll(file.stamp(), false),
        ExternalChangeAction::Unchanged
    );

    std::fs::write(&file.0, "version 2").expect("external write");
    let v2 = file.stamp().expect("v2 stamp");
    assert_eq!(
        clean.poll(Some(v2), false),
        ExternalChangeAction::AutoReload(v2)
    );
    assert_eq!(
        dirty.poll(Some(v2), true),
        ExternalChangeAction::NotifyConflict(v2)
    );
    assert_eq!(dirty.badge(), " [Changed on disk]");
    assert_eq!(dirty.poll(Some(v2), true), ExternalChangeAction::Unchanged);
    assert_eq!(
        dirty.badge(),
        " [Changed on disk]",
        "badge outlives the notice"
    );

    std::fs::write(&file.0, "a third version").expect("second external write");
    let v3 = file.stamp().expect("v3 stamp");
    assert_eq!(
        dirty.poll(Some(v3), true),
        ExternalChangeAction::NotifyConflict(v3)
    );
    // Undoing every edit makes the tab clean again, so it catches up with the disk.
    assert_eq!(
        dirty.poll(Some(v3), false),
        ExternalChangeAction::AutoReload(v3)
    );
}

#[test]
fn issue_100_save_asks_only_when_the_disk_holds_someone_elses_version() {
    let file = TempFile::new("save.md", "v1");
    let base = DiskBaseline::synced(file.stamp());
    assert_eq!(base.overwrite_warning(file.stamp(), false), None);

    std::fs::write(&file.0, "written by an agent").expect("external write");
    let warning = base.overwrite_warning(file.stamp(), false);
    assert!(warning.is_some_and(|w| w.contains("changed by another program")));

    // Our own save re-reads the stamp, so neither the next save nor the next poll reacts to it.
    std::fs::write(&file.0, "our own save").expect("own save");
    let mut saved = DiskBaseline::synced(file.stamp());
    assert_eq!(saved.overwrite_warning(file.stamp(), false), None);
    assert_eq!(
        saved.poll(file.stamp(), true),
        ExternalChangeAction::Unchanged
    );
    assert_eq!(saved.badge(), "");
}

#[test]
fn issue_100_atomic_rename_replacement_is_an_external_change() {
    let file = TempFile::new("rename.md", "original");
    let staged = TempFile::new("rename.md.tmp", "replacement text");
    let mut base = DiskBaseline::synced(file.stamp());
    std::fs::rename(&staged.0, &file.0).expect("atomic replace");
    let now = file.stamp().expect("replacement stamp");
    assert!(base.overwrite_warning(Some(now), false).is_some());
    assert_eq!(
        base.poll(Some(now), false),
        ExternalChangeAction::AutoReload(now)
    );
}

#[test]
fn issue_100_deleted_file_is_reported_once_and_can_be_written_back() {
    let file = TempFile::new("delete.md", "v1");
    let first = file.stamp();
    let mut base = DiskBaseline::synced(first);
    std::fs::remove_file(&file.0).expect("external delete");
    assert_eq!(
        base.poll(file.stamp(), false),
        ExternalChangeAction::FileMissing
    );
    assert_eq!(
        base.poll(file.stamp(), false),
        ExternalChangeAction::Unchanged
    );
    assert_eq!(base.badge(), " [Deleted on disk]");
    assert_eq!(
        base.overwrite_warning(file.stamp(), false),
        None,
        "nothing to lose"
    );

    // Moved away and back: same stamp, so the badge clears without a reload.
    assert_eq!(base.poll(first, false), ExternalChangeAction::Unchanged);
    assert_eq!(base.badge(), "");
}

#[test]
fn issue_100_recovered_draft_and_save_as_ask_before_replacing_an_existing_file() {
    let file = TempFile::new("draft.md", "on disk");
    let mut draft = DiskBaseline::recovered_draft(file.stamp());
    assert_eq!(
        draft.poll(file.stamp(), true),
        ExternalChangeAction::Unchanged
    );
    assert!(draft
        .overwrite_warning(file.stamp(), false)
        .is_some_and(|w| w.contains("recovered draft")));
    assert_eq!(draft.overwrite_warning(None, false), None);

    let base = DiskBaseline::synced(file.stamp());
    assert_eq!(
        base.overwrite_warning(file.stamp(), true),
        Some("already exists.")
    );
    assert_eq!(base.overwrite_warning(None, true), None, "new file name");
    // An untitled tab has no baseline; picking an existing file still asks.
    assert!(DiskBaseline::default()
        .overwrite_warning(file.stamp(), true)
        .is_some());
}

#[test]
fn issue_100_failed_reload_is_reported_once_and_retried() {
    let file = TempFile::new("unreadable.one", "v1");
    let mut base = DiskBaseline::synced(file.stamp());
    std::fs::write(&file.0, "half-written section").expect("external write");
    let now = file.stamp().expect("stamp");
    assert_eq!(
        base.poll(Some(now), false),
        ExternalChangeAction::AutoReload(now)
    );
    assert!(base.reload_failed(now));
    assert_eq!(
        base.poll(Some(now), false),
        ExternalChangeAction::AutoReload(now)
    );
    assert!(!base.reload_failed(now));
    assert_eq!(base.badge(), " [Changed on disk]");
}

#[test]
fn issue_100_caret_follows_text_across_a_reload() {
    // Lines added above the caret push it down; lines removed above pull it up.
    assert_eq!(map_char_offset("a\nb\ncaret", "a\nnew é\nb\ncaret", 4), 10);
    assert_eq!(map_char_offset("a\nb\ncaret", "caret", 4), 0);
    // Text appended below the caret leaves it alone, including at the old end of file.
    assert_eq!(map_char_offset("log 1\n", "log 1\nlog 2\n", 3), 3);
    assert_eq!(map_char_offset("log 1\n", "log 1\nlog 2\n", 6), 6);
    // Repeated characters must not let the shared prefix and suffix overlap.
    assert_eq!(map_char_offset("aaaa", "aa", 4), 2);
    assert_eq!(map_char_offset("aa", "aaaa", 2), 2);
    // Inside the rewritten part, or with nothing left, the result stays within the new text.
    assert_eq!(map_char_offset("x12345y", "xZy", 4), 2);
    assert_eq!(map_char_offset("gone", "", 4), 0);
    assert_eq!(map_char_offset("", "", 0), 0);
}
