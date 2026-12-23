//! Linux GTK 3 `Replace in Files` two-step preview -> confirm execution & clean-tab reload.

use std::path::{Path, PathBuf};

use notezero::core::find_in_files::{canonical_key, FindInFilesOptions};
use notezero::core::replace_in_files::{replace_in_directory, ReplaceInFilesOptions};
use notezero::core::search::{SearchMode, SearchOptions};

use crate::linux::find_in_files_dialog::{
    cancel_active_search, clear_list_box, read_entry, FindFilesState, MAX_DISPLAY_RESULTS,
};
use crate::linux::gtk_ffi::{cstr, GPointer};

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
        .filter(|t| t.dirty)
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
                    if app.tabs[i].dirty {
                        continue;
                    }
                    let Some(ref p) = app.tabs[i].path else {
                        continue;
                    };
                    let tp = Path::new(p);
                    let tk = canonical_key(tp);
                    if !written_keys.contains(&tk) {
                        continue;
                    }
                    if let Ok(bytes) = std::fs::read(tp) {
                        let dec = notezero::core::encoding::decode_bytes(&bytes);
                        app.tabs[i].encoding = dec.encoding;
                        app.tabs[i].line_ending = dec.line_ending;
                        app.tabs[i].full_text = dec.text.clone();
                        app.tabs[i].undo.reset(dec.text);
                        app.tabs[i].dirty = false;
                        app.tabs[i].fold.unfold_all();
                        crate::linux::fold_gutter_gtk::reload_projected_buffer(app, i);
                    }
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
