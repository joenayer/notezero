//! Linux GTK 3 `Replace in Files` two-step preview -> confirm execution & clean-tab reload.

use std::path::{Path, PathBuf};

use notezero::core::file_watch::FileStamp;
use notezero::core::find_in_files::{canonical_key, FindInFilesOptions};
use notezero::core::replace_in_files::{replace_in_directory, ReplaceInFilesOptions};
use notezero::core::search::{SearchMode, SearchOptions};

use crate::linux::find_in_files_dialog::{
    cancel_active_search, clear_list_box, read_entry, FindFilesState, MAX_DISPLAY_RESULTS,
};
use crate::linux::gtk_ffi::{cstr, GPointer};
use crate::linux::watch_and_compare_gtk::reload_tab_from_disk_inner;

/// Returns true when an open tab has unsaved text or metadata (Encoding/EOL) edits.
pub(crate) fn is_tab_unsaved_for_replace(dirty: bool, meta_dirty: bool) -> bool {
    notezero::core::find_in_files::is_tab_unsaved(dirty, meta_dirty, false)
}

/// Returns true when an open tab is clean and its canonical path was written by Replace in Files.
pub(crate) fn should_reload_tab_after_replace(
    dirty: bool,
    meta_dirty: bool,
    path: Option<&str>,
    written_keys: &[String],
) -> bool {
    if is_tab_unsaved_for_replace(dirty, meta_dirty) {
        return false;
    }
    let Some(p) = path else {
        return false;
    };
    written_keys.contains(&canonical_key(Path::new(p)))
}

pub(crate) unsafe extern "C" fn on_replace_in_files(_w: GPointer, data: GPointer) {
    let state = &mut *(data as *mut FindFilesState);
    let app = &mut *state.app;
    let query = read_entry(app, state.query_entry);
    if query.is_empty() {
        (app.gtk.gtk_label_set_text)(
            state.status_lbl,
            cstr("Enter a search query before replacing.").as_ptr(),
        );
        return;
    }
    let folder = read_entry(app, state.folder_entry);
    let root = PathBuf::from(if folder.trim().is_empty() {
        "."
    } else {
        folder.trim()
    });
    let replacement = read_entry(app, state.replace_entry);
    let include = read_entry(app, state.include_entry);
    let exclude = read_entry(app, state.exclude_entry);
    let cs = (app.gtk.gtk_toggle_button_get_active)(state.chk_case) != 0;
    let ww = (app.gtk.gtk_toggle_button_get_active)(state.chk_word) != 0;
    let rx = (app.gtk.gtk_toggle_button_get_active)(state.chk_regex) != 0;
    let sig = format!(
        "{}\0{}\0{}\0{}\0{}\0{cs}{ww}{rx}",
        root.display(),
        query,
        replacement,
        include,
        exclude
    );

    let mut search = FindInFilesOptions::new(root, &query);
    search.include_globs = include;
    search.exclude_globs = exclude;
    search.search_opts = SearchOptions {
        case_sensitive: cs,
        whole_word: ww,
        wrap_around: true,
    };
    search.mode = if rx {
        SearchMode::Regex
    } else {
        SearchMode::Normal
    };
    let dirty_paths: Vec<PathBuf> = app
        .tabs
        .iter()
        .filter(|t| t.dirty || t.meta_dirty)
        .filter_map(|t| t.path.as_ref().map(PathBuf::from))
        .collect();

    cancel_active_search(state);
    clear_list_box(state);

    let confirmed = state.armed_replace_sig.as_deref() == Some(sig.as_str());
    let mut opts = ReplaceInFilesOptions::new(search, &replacement);
    opts.dry_run = !confirmed;
    opts.skip_dirty_open_paths = dirty_paths;

    match replace_in_directory(&opts) {
        Err(err) => {
            state.armed_replace_sig = None;
            (app.gtk.gtk_button_set_label)(state.replace_btn, cstr("Replace in Files").as_ptr());
            (app.gtk.gtk_label_set_text)(
                state.status_lbl,
                cstr(&format!("Replace error: {err}")).as_ptr(),
            );
        }
        Ok(summary) => {
            for o in summary.outcomes.iter().take(MAX_DISPLAY_RESULTS) {
                let lbl = (app.gtk.gtk_label_new)(
                    cstr(&format!(
                        "{}  ({} replacement(s))",
                        o.rel_path, o.replacements
                    ))
                    .as_ptr(),
                );
                (app.gtk.gtk_label_set_xalign)(lbl, 0.0);
                (app.gtk.gtk_list_box_insert)(state.list_box, lbl, -1);
            }
            (app.gtk.gtk_widget_show_all)(state.list_box);
            if !confirmed {
                if summary.total_replacements == 0 {
                    state.armed_replace_sig = None;
                    (app.gtk.gtk_button_set_label)(
                        state.replace_btn,
                        cstr("Replace in Files").as_ptr(),
                    );
                    (app.gtk.gtk_label_set_text)(
                        state.status_lbl,
                        cstr("No matches to replace (0 files).").as_ptr(),
                    );
                } else {
                    state.armed_replace_sig = Some(sig);
                    (app.gtk.gtk_button_set_label)(
                        state.replace_btn,
                        cstr("Confirm Replace").as_ptr(),
                    );
                    let msg = format!(
                        "Preview: {} replacement(s) in {} file(s) ({} dirty skipped) — click 'Confirm Replace' to write.",
                        summary.total_replacements, summary.files_modified, summary.files_skipped_dirty
                    );
                    (app.gtk.gtk_label_set_text)(state.status_lbl, cstr(&msg).as_ptr());
                }
            } else {
                state.armed_replace_sig = None;
                (app.gtk.gtk_button_set_label)(
                    state.replace_btn,
                    cstr("Replace in Files").as_ptr(),
                );
                let written_keys: Vec<String> = summary
                    .outcomes
                    .iter()
                    .filter(|o| o.written)
                    .map(|o| canonical_key(&o.path))
                    .collect();
                for i in 0..app.tabs.len() {
                    if !should_reload_tab_after_replace(
                        app.tabs[i].dirty,
                        app.tabs[i].meta_dirty,
                        app.tabs[i].path.as_deref(),
                        &written_keys,
                    ) {
                        continue;
                    }
                    let Some(path) = app.tabs[i].path.clone() else {
                        continue;
                    };
                    let pre_read_stamp = FileStamp::read_from_path(&path);
                    reload_tab_from_disk_inner(app, i, &path, pre_read_stamp);
                }
                let msg = format!(
                    "Replaced {} occurrence(s) in {} file(s) ({} dirty skipped, {} errors).",
                    summary.total_replacements,
                    summary.files_modified,
                    summary.files_skipped_dirty,
                    summary.files_errored
                );
                (app.gtk.gtk_label_set_text)(state.status_lbl, cstr(&msg).as_ptr());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::watch_and_compare_gtk::TabWatchState;
    use notezero::core::file_watch::ExternalChangeAction;

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn issue_203_replace_in_files_syncs_watch_stamp_and_avoids_false_conflict() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "nz_issue_203_rif_watch_{}_{}",
            std::process::id(),
            unique
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = TempDirGuard(dir.clone());

        let file_path = dir.join("rif_clean.md");
        let meta_dirty_path = dir.join("rif_meta_dirty.md");
        let other_path = dir.join("rif_untouched.md");
        std::fs::write(&file_path, "# Title\n\nOLD_WORD here\n").unwrap();
        std::fs::write(&meta_dirty_path, "# Meta Dirty\n\nOLD_WORD here\n").unwrap();
        std::fs::write(&other_path, "# Untouched\n\nno match\n").unwrap();

        let path_str = file_path.to_string_lossy().into_owned();
        let meta_dirty_str = meta_dirty_path.to_string_lossy().into_owned();
        let other_str = other_path.to_string_lossy().into_owned();
        let non_canon_str = dir
            .join(".")
            .join("rif_clean.md")
            .to_string_lossy()
            .into_owned();

        let mut watch = TabWatchState::from_path(Some(&path_str));
        assert!(watch.last_known.is_some());

        // Simulate open tabs: clean tab + meta_dirty-only tab -> skip_dirty_open_paths must include meta_dirty.
        let open_tabs = [
            (false, false, Some(path_str.as_str())),
            (false, true, Some(meta_dirty_str.as_str())),
        ];
        let skip_dirty_open_paths: Vec<PathBuf> = open_tabs
            .iter()
            .filter(|(dirty, meta_dirty, _)| is_tab_unsaved_for_replace(*dirty, *meta_dirty))
            .filter_map(|(_, _, p)| p.map(PathBuf::from))
            .collect();
        assert_eq!(skip_dirty_open_paths, vec![meta_dirty_path.clone()]);

        // Execute Replace in Files (length changes from OLD_WORD to NEW_WORD_LONGER -> new FileStamp).
        let search = FindInFilesOptions::new(dir.clone(), "OLD_WORD");
        let mut opts = ReplaceInFilesOptions::new(search, "NEW_WORD_LONGER");
        opts.dry_run = false;
        opts.skip_dirty_open_paths = skip_dirty_open_paths;
        let summary = replace_in_directory(&opts).expect("replace_in_directory");
        assert_eq!(summary.files_modified, 1);
        assert_eq!(summary.files_skipped_dirty, 1);
        assert_eq!(summary.total_replacements, 1);
        assert_eq!(
            std::fs::read_to_string(&meta_dirty_path).unwrap(),
            "# Meta Dirty\n\nOLD_WORD here\n"
        );

        let written_keys: Vec<String> = summary
            .outcomes
            .iter()
            .filter(|o| o.written)
            .map(|o| canonical_key(&o.path))
            .collect();

        // Clean tab matches (including non-canonical path); dirty, meta_dirty, None, non-matching, or empty written_keys must not reload.
        assert!(should_reload_tab_after_replace(
            false,
            false,
            Some(&path_str),
            &written_keys
        ));
        assert!(should_reload_tab_after_replace(
            false,
            false,
            Some(&non_canon_str),
            &written_keys
        ));
        assert!(!should_reload_tab_after_replace(
            true,
            false,
            Some(&path_str),
            &written_keys
        ));
        assert!(!should_reload_tab_after_replace(
            false,
            true,
            Some(&path_str),
            &written_keys
        ));
        assert!(!should_reload_tab_after_replace(
            false,
            false,
            None,
            &written_keys
        ));
        assert!(!should_reload_tab_after_replace(
            false,
            false,
            Some(&other_str),
            &written_keys
        ));
        assert!(!should_reload_tab_after_replace(
            false,
            false,
            Some(&path_str),
            &[]
        ));

        // Before watch sync, stale stamp would trigger AutoReload (clean) or NotifyConflict (dirty)
        // and block Auto-Save because on-disk FileStamp != watch.last_known.
        let post_stamp = FileStamp::read_from_path(&path_str).expect("post-replace stamp");
        assert_eq!(
            watch.poll_stamp(Some(post_stamp), false),
            ExternalChangeAction::AutoReload(post_stamp)
        );
        assert_eq!(
            watch.poll_stamp(Some(post_stamp), true),
            ExternalChangeAction::NotifyConflict(post_stamp)
        );
        assert_ne!(watch.last_known, Some(post_stamp));

        // After watch sync (performed by reload_tab_from_disk_inner), no spurious reload or false
        // conflict fires and Auto-Save sees matching stamp.
        watch.mark_synced(post_stamp);
        assert_eq!(
            watch.poll_stamp(Some(post_stamp), false),
            ExternalChangeAction::Unchanged
        );
        assert_eq!(
            watch.poll_stamp(Some(post_stamp), true),
            ExternalChangeAction::Unchanged
        );
        assert_eq!(watch.last_known, Some(post_stamp));
    }
}
