//! Win32 UI integration for Macro Record & Playback (`Ctrl+Shift+R` / `Ctrl+Alt+P`)
//! and `.nzmacro` Save/Load dialogs.

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
    OPENFILENAMEW,
};

use notezero::core::macros::{
    parse_macro, replay_macro_checked, serialize_macro, MacroStep, MAX_MACRO_OUTPUT_BYTES,
};
use notezero::core::settings::ReaderMode;

use crate::win32::app::{AppState, StatusNotice, LARGE_FILE_THRESHOLD};
use crate::win32::dialogs::atomic_write_file;
use crate::win32::parity_features::mark_content_edited;
use crate::win32::{from_wide, to_wide};

/// Records `step` if macro recording is currently active.
pub(crate) fn record_macro_step(app: &mut AppState, step: MacroStep) {
    app.parity.macro_recorder.record(step);
}

/// Toggles macro recording on/off (`Ctrl+Shift+R`).
pub(crate) fn toggle_macro_recording(app: &mut AppState) {
    if app.parity.macro_recorder.is_recording() {
        let recorded = app.parity.macro_recorder.stop("Recorded Macro");
        let n = recorded.steps.len();
        app.status_notice = Some(if n == 0 {
            StatusNotice::warn("Macro recording stopped (0 steps recorded)")
        } else {
            StatusNotice::info(format!(
                "Macro recorded ({n} steps) — press Ctrl+Alt+P to replay"
            ))
        });
    } else {
        app.parity.macro_recorder.start();
        app.status_notice = Some(StatusNotice::info(
            "Recording macro... (Ctrl+Shift+R to stop)",
        ));
    }
    app.refresh_menus();
    app.invalidate();
}

/// Replays the last recorded or loaded macro against the active tab (`Ctrl+Alt+P`).
pub(crate) fn playback_macro(app: &mut AppState) {
    if app.tab().read_only {
        app.status_notice = Some(StatusNotice::warn("Document is read-only"));
        app.invalidate();
        return;
    }
    if app.parity.macro_recorder.is_recording() {
        app.status_notice = Some(StatusNotice::warn(
            "Stop macro recording (Ctrl+Shift+R) before playback",
        ));
        app.invalidate();
        return;
    }
    let Some(m) = app.parity.macro_recorder.last_macro().cloned() else {
        app.status_notice = Some(StatusNotice::warn(
            "No macro recorded — press Ctrl+Shift+R to record",
        ));
        app.invalidate();
        return;
    };
    app.sync_from_editor();
    let parse_now = app.settings.reader_mode != ReaderMode::Source;
    let mut bookmarks = app.tab().bookmarks.clone();
    let next = match replay_macro_checked(
        &app.tab().text,
        &m,
        1,
        &mut bookmarks,
        MAX_MACRO_OUTPUT_BYTES,
    ) {
        Ok(out) => out,
        Err(err) => {
            app.status_notice = Some(StatusNotice::warn(err));
            app.invalidate();
            return;
        }
    };
    let changed = next != app.tab().text;
    let steps = m.steps.len();
    if changed {
        let tab = app.tab_mut();
        tab.text = next;
        tab.bookmarks = bookmarks;
        if tab.text.len() <= LARGE_FILE_THRESHOLD {
            tab.undo.push(tab.text.clone());
        }
        tab.dirty = true;
        tab.reparse(parse_now);
        app.load_active_tab_into_editor();
        mark_content_edited(app);
    }
    app.status_notice = Some(StatusNotice::info(format!(
        "Replayed macro '{}' ({steps} steps{})",
        m.name,
        if changed { "" } else { ", no changes" }
    )));
    app.invalidate();
}

/// Opens a native Win32 Save dialog to write the last macro as `.nzmacro`.
pub(crate) fn save_macro_dialog(app: &mut AppState) {
    let Some(m) = app.parity.macro_recorder.last_macro().cloned() else {
        app.status_notice = Some(StatusNotice::warn("No macro recorded to save"));
        app.invalidate();
        return;
    };
    if let Some(path) = pick_macro_file(app.hwnd, true, "macro.nzmacro") {
        let content = serialize_macro(&m);
        match atomic_write_file(&path, content.as_bytes()) {
            Ok(()) => {
                app.status_notice = Some(StatusNotice::info(format!("Saved macro to {path}")));
            }
            Err(err) => {
                app.status_notice = Some(StatusNotice::warn(format!("Save macro failed: {err}")));
            }
        }
        app.invalidate();
    }
}

/// Opens a native Win32 Open dialog to load a `.nzmacro` file into the active macro slot.
pub(crate) fn load_macro_dialog(app: &mut AppState) {
    if let Some(path) = pick_macro_file(app.hwnd, false, "") {
        match std::fs::read_to_string(&path) {
            Ok(raw) => match parse_macro(&raw) {
                Some(m) => {
                    let msg = format!(
                        "Loaded macro '{}' ({} steps) — press Ctrl+Alt+P to replay",
                        m.name,
                        m.steps.len()
                    );
                    app.parity.macro_recorder.set_last(m);
                    app.status_notice = Some(StatusNotice::info(&msg));
                    app.refresh_menus();
                }
                None => {
                    app.status_notice = Some(StatusNotice::warn("Invalid or empty .nzmacro file"));
                }
            },
            Err(err) => {
                app.status_notice = Some(StatusNotice::warn(format!("Read macro failed: {err}")));
            }
        }
        app.invalidate();
    }
}

fn pick_macro_file(hwnd: HWND, save: bool, default_name: &str) -> Option<String> {
    let filter: Vec<u16> = "NoteZero Macro (*.nzmacro)\0*.nzmacro\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let def_ext = to_wide("nzmacro");
    let mut buf = vec![0u16; 4096];
    for (i, ch) in default_name.encode_utf16().enumerate().take(4095) {
        buf[i] = ch;
    }
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrDefExt = def_ext.as_ptr();
    ofn.Flags = if save {
        OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST
    } else {
        OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok != 0 {
        Some(from_wide(&buf))
    } else {
        None
    }
}
