//! Linux GTK 3 Macro Recording, Playback, and `.nzmacro` Save/Load (`core::macros`).

use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use notezero::core::bookmarks::BookmarkSet;
use notezero::core::macros::{
    parse_macro, replay_macro_checked, serialize_macro, Macro, MacroRecorder, MacroStep,
    MAX_MACRO_OUTPUT_BYTES,
};

use crate::linux::gtk_ffi::{GTK_FILE_CHOOSER_ACTION_OPEN, GTK_FILE_CHOOSER_ACTION_SAVE};
use crate::linux::reader_interactive::{record_undo_transition, set_status_notice};
use crate::linux::{fold_gutter_gtk, session_io, source_highlight, LinuxApp};

const MAX_MACRO_FILE_BYTES: u64 = 1024 * 1024;

/// Result of toggling macro recording on/off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MacroToggleOutcome {
    Started,
    StoppedWithSteps(usize),
    StoppedEmpty,
}

/// Toggles macro recording on `recorder` and returns the structured outcome.
pub(crate) fn toggle_macro_recording(recorder: &mut MacroRecorder) -> MacroToggleOutcome {
    if recorder.is_recording() {
        let recorded = recorder.stop("Recorded Macro");
        let n = recorded.steps.len();
        if n == 0 {
            MacroToggleOutcome::StoppedEmpty
        } else {
            MacroToggleOutcome::StoppedWithSteps(n)
        }
    } else {
        recorder.start();
        MacroToggleOutcome::Started
    }
}

/// Replays the last recorded/loaded macro against `text` with safety bounds.
pub(crate) fn apply_macro_replay(
    text: &str,
    recorder: &MacroRecorder,
    repeat: usize,
    bookmarks: &mut BookmarkSet,
) -> Result<(String, usize), String> {
    if recorder.is_recording() {
        return Err("Stop macro recording (Ctrl+Shift+R) before playback.".to_owned());
    }
    let Some(m) = recorder.last_macro() else {
        return Err("No macro recorded — press Ctrl+Shift+R to record.".to_owned());
    };
    let out = replay_macro_checked(text, m, repeat, bookmarks, MAX_MACRO_OUTPUT_BYTES)?;
    Ok((out, m.steps.len()))
}

/// Ensures a `.nzmacro` extension when saving a macro file.
pub(crate) fn ensure_nzmacro_extension(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".nzmacro") {
        path.to_owned()
    } else {
        format!("{path}.nzmacro")
    }
}

/// Saves `m` in `.nzmacro` format to `path` atomically (O_EXCL temp file, rejecting symlinks).
pub(crate) fn save_macro_to_path(m: &Macro, path: &Path) -> Result<usize, String> {
    if let Ok(md) = std::fs::symlink_metadata(path) {
        if md.file_type().is_symlink() {
            return Err("Refusing to overwrite symlink for macro export.".to_owned());
        }
    }
    let body = serialize_macro(m);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("macro.nzmacro");
    let pid = std::process::id();
    let mut tmp = None;
    let mut file = None;
    for attempt in 0u32..32 {
        let candidate = parent.join(format!(".{name}.nztmp.{pid}.{attempt}"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        opts.mode(0o600);
        match opts.open(&candidate) {
            Ok(f) => {
                tmp = Some(candidate);
                file = Some(f);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("Macro temp file creation failed: {e}")),
        }
    }
    let (Some(tmp_path), Some(mut f)) = (tmp, file) else {
        return Err("Failed to allocate unique temp file for macro export.".to_owned());
    };
    if let Err(e) = f.write_all(body.as_bytes()).and_then(|()| f.sync_all()) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Macro write failed: {e}"));
    }
    drop(f);
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Macro rename failed: {e}"));
    }
    Ok(body.len())
}

/// Loads and parses a `.nzmacro` file from `path` (regular file, bounded 1 MiB read, non-empty).
pub(crate) fn load_macro_from_path(path: &Path) -> Result<Macro, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Failed to open macro file: {e}"))?;
    let md = file
        .metadata()
        .map_err(|e| format!("Failed to stat macro file: {e}"))?;
    if !md.is_file() {
        return Err("Macro path is not a regular file.".to_owned());
    }
    if md.len() > MAX_MACRO_FILE_BYTES {
        return Err("Macro file exceeds 1 MiB safety limit.".to_owned());
    }
    let mut raw = String::new();
    file.take(MAX_MACRO_FILE_BYTES + 1)
        .read_to_string(&mut raw)
        .map_err(|e| format!("Failed to read macro: {e}"))?;
    if raw.len() as u64 > MAX_MACRO_FILE_BYTES {
        return Err("Macro file exceeds 1 MiB safety limit.".to_owned());
    }
    let m = parse_macro(&raw).ok_or_else(|| "Invalid .nzmacro file format.".to_owned())?;
    if m.steps.is_empty() {
        return Err("Macro file contains 0 steps.".to_owned());
    }
    Ok(m)
}

/// Records `step` into the active Linux macro recorder when recording is enabled.
pub(crate) fn record_macro_step(app: &mut LinuxApp, step: MacroStep) {
    app.macro_recorder.record(step);
}

/// Toggles macro recording on/off (`Ctrl+Shift+R`).
pub(crate) unsafe fn toggle_macro_recording_active(app: &mut LinuxApp) {
    let msg = match toggle_macro_recording(&mut app.macro_recorder) {
        MacroToggleOutcome::Started => "Recording macro... (Ctrl+Shift+R to stop)".to_owned(),
        MacroToggleOutcome::StoppedEmpty => "Macro recording stopped (0 steps recorded)".to_owned(),
        MacroToggleOutcome::StoppedWithSteps(n) => {
            let noun = if n == 1 { "step" } else { "steps" };
            format!("Macro recorded ({n} {noun}) — press Ctrl+Alt+P to replay")
        }
    };
    set_status_notice(app, &msg);
}

/// Applies transformed text + bookmarks back into active tab `idx` with undo & GTK sync.
unsafe fn commit_tab_transform(
    app: &mut LinuxApp,
    idx: usize,
    old_text: &str,
    new_text: String,
    new_bookmarks: BookmarkSet,
) -> bool {
    let text_changed = new_text != old_text;
    let bookmarks_changed = new_bookmarks != app.tabs[idx].bookmarks;
    if !text_changed && !bookmarks_changed {
        return false;
    }
    app.tabs[idx].bookmarks = new_bookmarks;
    if text_changed {
        if !app.tabs[idx].fold.collapsed_lines().is_empty() {
            app.tabs[idx].fold.unfold_all();
        }
        app.tabs[idx].full_text = new_text.clone();
        let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
        {
            let _suppress = crate::linux::gtk_ffi::SuppressChangeGuard::enter();
            app.gtk.write_buffer(src_buf, &new_text);
        }
        source_highlight::refresh_tab_syntax(app, idx);
        record_undo_transition(&mut app.tabs[idx], old_text, &new_text);
        app.last_find_char_offset = None;
    }
    fold_gutter_gtk::queue_gutter_redraw(app, idx);
    app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
    app.refresh_reader_and_status(idx);
    session_io::mark_session_dirty(app);
    true
}

/// Replays the last recorded or loaded macro against the active tab (`Ctrl+Alt+P`).
pub(crate) unsafe fn playback_macro_active(app: &mut LinuxApp) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if app.tabs[idx].read_only {
        set_status_notice(app, "Document is read-only — cannot replay macro.");
        return;
    }
    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let mut bookmarks = app.tabs[idx].bookmarks.clone();
    let (next, steps) = match apply_macro_replay(&old_text, &app.macro_recorder, 1, &mut bookmarks)
    {
        Ok(res) => res,
        Err(err) => {
            set_status_notice(app, &err);
            return;
        }
    };
    let name = app
        .macro_recorder
        .last_macro()
        .map(|m| m.name.clone())
        .unwrap_or_else(|| "Macro".to_owned());
    let changed = commit_tab_transform(app, idx, &old_text, next, bookmarks);
    let suffix = if changed { "" } else { ", no changes" };
    let noun = if steps == 1 { "step" } else { "steps" };
    set_status_notice(
        app,
        &format!("Replayed macro '{name}' ({steps} {noun}{suffix})"),
    );
}

/// Executes a single recordable `MacroStep` on the active tab and records it if recording.
pub(crate) unsafe fn run_macro_step_active(app: &mut LinuxApp, step: MacroStep, label: &str) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if app.tabs[idx].read_only {
        set_status_notice(app, "Document is read-only.");
        return;
    }
    let old_text = fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[idx]);
    let mut bookmarks = app.tabs[idx].bookmarks.clone();
    let single = Macro {
        name: label.to_owned(),
        steps: vec![step.clone()],
    };
    let next = match replay_macro_checked(
        &old_text,
        &single,
        1,
        &mut bookmarks,
        MAX_MACRO_OUTPUT_BYTES,
    ) {
        Ok(out) => out,
        Err(err) => {
            set_status_notice(app, &err);
            return;
        }
    };
    record_macro_step(app, step);
    let changed = commit_tab_transform(app, idx, &old_text, next, bookmarks);
    let suffix = if changed { "" } else { " (no changes)" };
    set_status_notice(app, &format!("{label}{suffix}"));
}

/// Opens a native GTK Save dialog to save the last macro as `.nzmacro`.
pub(crate) unsafe fn save_macro_dialog(app: &mut LinuxApp) {
    if app.macro_recorder.is_recording() {
        set_status_notice(
            app,
            "Stop macro recording (Ctrl+Shift+R) before saving a macro.",
        );
        return;
    }
    let Some(m) = app.macro_recorder.last_macro().cloned() else {
        set_status_notice(
            app,
            "No macro to save — record one with Ctrl+Shift+R first.",
        );
        return;
    };
    let Some(raw) = app.choose_file(GTK_FILE_CHOOSER_ACTION_SAVE, "Save Macro (.nzmacro)") else {
        return;
    };
    let final_path = ensure_nzmacro_extension(&raw);
    match save_macro_to_path(&m, Path::new(&final_path)) {
        Ok(bytes) => set_status_notice(
            app,
            &format!("Saved macro '{}' ({bytes} bytes) → {final_path}", m.name),
        ),
        Err(err) => set_status_notice(app, &err),
    }
}

/// Opens a native GTK Open dialog to load a `.nzmacro` file into the macro recorder.
pub(crate) unsafe fn load_macro_dialog(app: &mut LinuxApp) {
    if app.macro_recorder.is_recording() {
        set_status_notice(
            app,
            "Stop macro recording (Ctrl+Shift+R) before loading a macro.",
        );
        return;
    }
    let Some(raw) = app.choose_file(GTK_FILE_CHOOSER_ACTION_OPEN, "Load Macro (.nzmacro)") else {
        return;
    };
    match load_macro_from_path(Path::new(&raw)) {
        Ok(m) => {
            let name = m.name.clone();
            let n = m.steps.len();
            app.macro_recorder.set_last(m);
            let noun = if n == 1 { "step" } else { "steps" };
            set_status_notice(
                app,
                &format!("Loaded macro '{name}' ({n} {noun}) — press Ctrl+Alt+P to replay"),
            );
        }
        Err(err) => set_status_notice(app, &err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::macros::{MacroLineOp, MacroStep};

    #[test]
    fn toggle_macro_recording_transitions_start_empty_and_non_empty() {
        let mut rec = MacroRecorder::default();
        assert_eq!(
            toggle_macro_recording(&mut rec),
            MacroToggleOutcome::Started
        );
        assert!(rec.is_recording());
        assert_eq!(
            toggle_macro_recording(&mut rec),
            MacroToggleOutcome::StoppedEmpty
        );
        assert!(!rec.is_recording());
        assert!(rec.last_macro().is_none());

        assert_eq!(
            toggle_macro_recording(&mut rec),
            MacroToggleOutcome::Started
        );
        rec.record(MacroStep::LineOp(MacroLineOp::TrimTrailing));
        rec.record(MacroStep::LineOp(MacroLineOp::RemoveEmpty));
        assert_eq!(
            toggle_macro_recording(&mut rec),
            MacroToggleOutcome::StoppedWithSteps(2)
        );
        assert_eq!(rec.last_macro().map(|m| m.steps.len()), Some(2));
    }

    #[test]
    fn apply_macro_replay_transforms_text_and_errors_when_empty_or_recording() {
        let mut rec = MacroRecorder::default();
        let mut bm = BookmarkSet::default();
        assert!(apply_macro_replay("a\nb\n", &rec, 1, &mut bm).is_err());

        rec.start();
        rec.record(MacroStep::LineOp(MacroLineOp::TrimTrailing));
        assert!(apply_macro_replay("a  \n", &rec, 1, &mut bm).is_err());
        rec.record(MacroStep::LineOp(MacroLineOp::SortAsc));
        rec.stop("clean_sort");

        let (out, steps) = apply_macro_replay("b  \na \n", &rec, 1, &mut bm).expect("replay");
        assert_eq!(steps, 2);
        assert_eq!(out, "a\nb\n");
    }

    #[test]
    fn ensure_nzmacro_extension_appends_only_when_missing() {
        assert_eq!(ensure_nzmacro_extension("/tmp/demo"), "/tmp/demo.nzmacro");
        assert_eq!(
            ensure_nzmacro_extension("/tmp/demo.nzmacro"),
            "/tmp/demo.nzmacro"
        );
        assert_eq!(
            ensure_nzmacro_extension("/tmp/demo.NZMACRO"),
            "/tmp/demo.NZMACRO"
        );
    }

    #[test]
    fn save_and_load_macro_roundtrips_and_rejects_invalid_or_symlink() {
        let mut rec = MacroRecorder::default();
        rec.start();
        rec.record(MacroStep::CleanAi);
        rec.record(MacroStep::LineOp(MacroLineOp::Dedupe));
        let m = rec.stop("roundtrip");

        let dir = std::env::temp_dir().join(format!("notezero_macro_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("sample.nzmacro");
        let bytes = save_macro_to_path(&m, &file).expect("save");
        assert!(bytes > 0);
        let loaded = load_macro_from_path(&file).expect("load");
        assert_eq!(loaded, m);

        let bad = dir.join("bad.nzmacro");
        std::fs::write(&bad, "not a valid macro").expect("write bad");
        assert!(load_macro_from_path(&bad).is_err());

        #[cfg(unix)]
        {
            let link = dir.join("link.nzmacro");
            std::os::unix::fs::symlink(&file, &link).expect("symlink");
            assert!(save_macro_to_path(&m, &link).is_err());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn issue_144_suppress_change_guard_survives_opaque_ffi_and_prevents_phantom_empty_undo() {
        use crate::linux::gtk_ffi::{is_change_suppressed, SuppressChangeGuard};
        use notezero::core::undo::UndoStack;

        #[inline(never)]
        extern "C" fn simulated_gtk_set_text(
            stack_ptr: *mut UndoStack,
            on_changed: extern "C" fn(*mut UndoStack, *const u8, usize),
            text_ptr: *const u8,
            text_len: usize,
        ) {
            // GTK's gtk_text_buffer_set_text deletes existing content (""), then inserts new text.
            on_changed(stack_ptr, b"".as_ptr(), 0);
            on_changed(stack_ptr, text_ptr, text_len);
        }

        #[inline(never)]
        extern "C" fn simulated_on_buffer_changed(
            stack_ptr: *mut UndoStack,
            ptr: *const u8,
            len: usize,
        ) {
            if is_change_suppressed() {
                return;
            }
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
            let text = String::from_utf8_lossy(bytes).into_owned();
            unsafe {
                let _ = (*stack_ptr).push(text);
            }
        }

        let orig = "banana   \n\napple  \nbanana   \ncherry \n";
        let sorted = "\napple  \nbanana   \nbanana   \ncherry \n";
        let mut undo = UndoStack::new(orig.to_owned());
        assert!(!is_change_suppressed());

        let ffi_call = std::hint::black_box(simulated_gtk_set_text);
        {
            let _outer = SuppressChangeGuard::enter();
            assert!(is_change_suppressed());
            {
                let _inner = SuppressChangeGuard::enter();
                assert!(is_change_suppressed());
            }
            // Inner drop must NOT clear outer suppression (re-entrant depth counter).
            assert!(is_change_suppressed());
            ffi_call(
                &mut undo,
                simulated_on_buffer_changed,
                sorted.as_ptr(),
                sorted.len(),
            );
        }
        assert!(!is_change_suppressed());
        let _ = undo.record_transition(orig, sorted.to_owned());

        // 1st Ctrl+Z must restore `orig` directly, never phantom "".
        assert_eq!(undo.undo(), Some(orig));
        assert!(undo.is_at_saved());
        // 1st Ctrl+Y must restore `sorted` directly, never phantom "".
        assert_eq!(undo.redo(), Some(sorted));
    }

    #[test]
    fn issue_210_linux_macro_recorder_captures_case_and_bookmark_delete_steps() {
        use crate::linux::bookmark_ops_gtk::{macro_step_for_bookmark_op, BookmarkBulkOp};
        use crate::linux::text_ops_gtk::{macro_step_for_text_op, LinuxTextOp};
        use notezero::core::text_ops::TextCase;

        assert_eq!(
            macro_step_for_text_op(LinuxTextOp::ConvertUppercase),
            Some(MacroStep::CaseConvert(TextCase::Upper))
        );
        assert_eq!(
            macro_step_for_text_op(LinuxTextOp::ConvertLowercase),
            Some(MacroStep::CaseConvert(TextCase::Lower))
        );
        assert_eq!(
            macro_step_for_text_op(LinuxTextOp::ConvertTitleCase),
            Some(MacroStep::CaseConvert(TextCase::Title))
        );
        assert_eq!(macro_step_for_text_op(LinuxTextOp::MoveLinesUp), None);
        assert_eq!(macro_step_for_text_op(LinuxTextOp::MoveLinesDown), None);

        assert_eq!(
            macro_step_for_bookmark_op(BookmarkBulkOp::DeleteBookmarked),
            Some(MacroStep::DeleteBookmarkedLines)
        );
        assert_eq!(
            macro_step_for_bookmark_op(BookmarkBulkOp::DeleteUnbookmarked),
            Some(MacroStep::DeleteUnbookmarkedLines)
        );
        assert_eq!(macro_step_for_bookmark_op(BookmarkBulkOp::Invert), None);
        assert_eq!(
            macro_step_for_bookmark_op(BookmarkBulkOp::CopyBookmarked),
            None
        );
        assert_eq!(
            macro_step_for_bookmark_op(BookmarkBulkOp::CutBookmarked),
            None
        );

        // Issue #210 exact repro: record UPPERCASE + SortAsc, replay on "delta\nalpha" -> "ALPHA\nDELTA"
        let mut rec = MacroRecorder::default();
        assert_eq!(
            toggle_macro_recording(&mut rec),
            MacroToggleOutcome::Started
        );
        if let Some(step) = macro_step_for_text_op(LinuxTextOp::ConvertUppercase) {
            rec.record(step);
        }
        rec.record(MacroStep::LineOp(MacroLineOp::SortAsc));
        assert_eq!(
            toggle_macro_recording(&mut rec),
            MacroToggleOutcome::StoppedWithSteps(2)
        );
        let mut bm = BookmarkSet::default();
        let (replayed, steps) = match apply_macro_replay("delta\nalpha", &rec, 1, &mut bm) {
            Ok(v) => v,
            Err(e) => panic!("replay failed: {e}"),
        };
        assert_eq!(steps, 2);
        assert_eq!(replayed, "ALPHA\nDELTA");

        // Bookmark delete steps replay faithfully via MacroRecorder
        let mut bm_rec = MacroRecorder::default();
        assert_eq!(
            toggle_macro_recording(&mut bm_rec),
            MacroToggleOutcome::Started
        );
        if let Some(step) = macro_step_for_bookmark_op(BookmarkBulkOp::DeleteBookmarked) {
            bm_rec.record(step);
        }
        assert_eq!(
            toggle_macro_recording(&mut bm_rec),
            MacroToggleOutcome::StoppedWithSteps(1)
        );
        bm.toggle(1);
        let (after_del, _) = match apply_macro_replay("keep0\ndrop1\nkeep2", &bm_rec, 1, &mut bm) {
            Ok(v) => v,
            Err(e) => panic!("bookmark delete replay failed: {e}"),
        };
        assert_eq!(after_del, "keep0\nkeep2");

        let mut unm_rec = MacroRecorder::default();
        assert_eq!(
            toggle_macro_recording(&mut unm_rec),
            MacroToggleOutcome::Started
        );
        if let Some(step) = macro_step_for_bookmark_op(BookmarkBulkOp::DeleteUnbookmarked) {
            unm_rec.record(step);
        }
        assert_eq!(
            toggle_macro_recording(&mut unm_rec),
            MacroToggleOutcome::StoppedWithSteps(1)
        );
        let mut bm2 = BookmarkSet::default();
        bm2.toggle(1);
        let (after_unm, _) = match apply_macro_replay("drop0\nkeep1\ndrop2", &unm_rec, 1, &mut bm2)
        {
            Ok(v) => v,
            Err(e) => panic!("unbookmarked delete replay failed: {e}"),
        };
        assert_eq!(after_unm, "keep1");
    }
}
