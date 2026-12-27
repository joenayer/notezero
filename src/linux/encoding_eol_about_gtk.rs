//! Linux GTK 3 parity for direct Encoding selection (UTF-8, UTF-8 with BOM, UTF-16 LE, UTF-16 BE,
//! ANSI), direct Line Ending selection (Unix LF, Windows CRLF, Macintosh CR), and Help: About NoteZero.

use std::ffi::c_int;
use std::sync::atomic::{AtomicBool, Ordering};

use notezero::core::encoding::{
    count_lossy_ansi_chars, format_lossy_save_warning, resolve_lossy_save, Encoding, LineEnding,
    LossySaveChoice, LossySavePlan,
};

use crate::linux::gtk_ffi::{
    cstr, GPointer, GtkLib, GTK_RESPONSE_CANCEL, GTK_RESPONSE_NO, GTK_RESPONSE_YES,
};
use crate::linux::reader_interactive::{self, set_status_notice};
use crate::linux::{session_io, tab_ops_gtk, LinuxApp};

const RESP_OK: c_int = -5;
const RESP_NONE: c_int = -1;

static ABOUT_ACTIVE: AtomicBool = AtomicBool::new(false);

struct AboutGuard;

impl Drop for AboutGuard {
    fn drop(&mut self) {
        ABOUT_ACTIVE.store(false, Ordering::SeqCst);
    }
}

/// Computes the next encoding state, whether the tab metadata actually changed, and the status
/// bar notice. Selecting the already-active encoding is an idempotent no-op so clean tabs are
/// never spuriously marked dirty.
pub(crate) fn apply_encoding_change(
    current: Encoding,
    target: Encoding,
) -> (Encoding, bool, String) {
    if current == target {
        (
            current,
            false,
            format!("Encoding already {}", target.display_name()),
        )
    } else {
        (
            target,
            true,
            format!("Encoding set to {}", target.display_name()),
        )
    }
}

/// Computes the next line-ending state, whether the tab metadata actually changed, and the status
/// bar notice. Selecting the already-active line ending is an idempotent no-op.
pub(crate) fn apply_line_ending_change(
    current: LineEnding,
    target: LineEnding,
) -> (LineEnding, bool, String) {
    if current == target {
        (
            current,
            false,
            format!("Line ending already {}", target.display_name()),
        )
    } else {
        (
            target,
            true,
            format!("Line ending set to {}", target.display_name()),
        )
    }
}

/// Formats the body text displayed inside the Linux GTK 3 About NoteZero dialog.
pub(crate) fn format_about_body(version: &str, portable: bool) -> String {
    let mode = if portable {
        "Portable (--portable)"
    } else {
        "Standard"
    };
    format!(
        "NoteZero {version}\n\
         Native Rust + GTK 3 Notepad & 19-Format Reader — zero bloat, zero Electron, zero telemetry.\n\
         Mode: {mode} | License: MIT OR Apache-2.0"
    )
}

/// Sets the active tab's file encoding directly (Win32 `IDM_ENC_*` / Notepad++ parity).
pub(crate) unsafe fn set_encoding_active(app: &mut LinuxApp, target: Encoding) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reader_interactive::reject_if_read_only(app, idx) {
        return;
    }
    let (next, changed, notice) = apply_encoding_change(app.tabs[idx].encoding, target);
    if changed {
        app.tabs[idx].encoding = next;
        app.tabs[idx].meta_dirty = true;
        app.tabs[idx].dirty = true;
        app.refresh_reader_and_status(idx);
    }
    set_status_notice(app, &notice);
}

/// Sets the active tab's line ending directly (Win32 `IDM_EOL_*` / Notepad++ parity).
pub(crate) unsafe fn set_line_ending_active(app: &mut LinuxApp, target: LineEnding) {
    let Some(idx) = app.active_index() else {
        return;
    };
    if reader_interactive::reject_if_read_only(app, idx) {
        return;
    }
    let (next, changed, notice) = apply_line_ending_change(app.tabs[idx].line_ending, target);
    if changed {
        app.tabs[idx].line_ending = next;
        app.tabs[idx].meta_dirty = true;
        app.tabs[idx].dirty = true;
        app.refresh_reader_and_status(idx);
    }
    set_status_notice(app, &notice);
}

/// Runs the modal About NoteZero dialog using raw `GtkLib` + parent `GtkWidget` pointers so no
/// `&mut LinuxApp` borrow is held alive across GTK's nested `gtk_dialog_run` main loop.
unsafe fn run_about_modal(gtk: *const GtkLib, parent: GPointer, body: &str) {
    if gtk.is_null() {
        return;
    }
    let g = &*gtk;
    let dlg = (g.gtk_dialog_new)();
    if dlg.is_null() {
        return;
    }
    (g.gtk_window_set_title)(dlg, cstr("About NoteZero").as_ptr());
    if !parent.is_null() {
        (g.gtk_window_set_transient_for)(dlg, parent);
    }
    let area = (g.gtk_dialog_get_content_area)(dlg);
    if !area.is_null() {
        let lbl = (g.gtk_label_new)(cstr(body).as_ptr());
        if !lbl.is_null() {
            (g.gtk_label_set_xalign)(lbl, 0.0);
            g.set_accessible_name(lbl, "About NoteZero Information");
            (g.gtk_box_pack_start)(area, lbl, 0, 0, 12);
        }
    }

    (g.gtk_dialog_add_button)(dlg, cstr("OK").as_ptr(), RESP_OK);
    (g.gtk_widget_show_all)(dlg);
    let resp = (g.gtk_dialog_run)(dlg);
    if resp != RESP_NONE {
        (g.gtk_widget_destroy)(dlg);
    }
}

/// Opens the native Linux GTK 3 About NoteZero dialog (`IDM_HELP_ABOUT` parity).
pub(crate) unsafe fn show_about_dialog(app: &mut LinuxApp) {
    if ABOUT_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let _guard = AboutGuard;
    let version = env!("CARGO_PKG_VERSION");
    let body = format_about_body(version, session_io::is_portable_mode());
    let app_ptr: *mut LinuxApp = app;
    let (gtk_ptr, parent) = {
        let app_ref = &*app_ptr;
        (&app_ref.gtk as *const GtkLib, app_ref.window)
    };
    run_about_modal(gtk_ptr, parent, &body);
    let app = &mut *app_ptr;
    if let Some(idx) = app.active_index() {
        tab_ops_gtk::focus_tab_pane(app, idx);
    }
    set_status_notice(app, &format!("NoteZero {version}"));
}

/// Allow-lists `GTK_RESPONSE_YES` (Save as UTF-8) and `GTK_RESPONSE_NO` (Save Lossy);
/// Cancel, Escape, and window-close (`-4`) always map to `LossySaveChoice::Cancel` (#205).
pub(crate) fn decide_lossy_save_response(resp: c_int) -> LossySaveChoice {
    match resp {
        GTK_RESPONSE_YES => LossySaveChoice::SaveAsUtf8,
        GTK_RESPONSE_NO => LossySaveChoice::SaveLossy,
        _ => LossySaveChoice::Cancel,
    }
}

/// Shows a confirmation dialog before overwriting a file with `?` replacement bytes under ANSI (#205).
pub(crate) unsafe fn prompt_lossy_ansi_save(
    app: &LinuxApp,
    encoding: Encoding,
    lossy_count: usize,
) -> LossySaveChoice {
    let dlg = (app.gtk.gtk_dialog_new)();
    if dlg.is_null() {
        return LossySaveChoice::Cancel;
    }
    (app.gtk.gtk_window_set_title)(dlg, cstr("Lossy Encoding Warning — NoteZero").as_ptr());
    if !app.window.is_null() {
        (app.gtk.gtk_window_set_transient_for)(dlg, app.window);
    }
    let area = (app.gtk.gtk_dialog_get_content_area)(dlg);
    let msg = format_lossy_save_warning(encoding, lossy_count);
    let lbl = (app.gtk.gtk_label_new)(cstr(&msg).as_ptr());
    if !area.is_null() && !lbl.is_null() {
        (app.gtk.gtk_box_pack_start)(area, lbl, 1, 1, 14);
    }
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Cancel").as_ptr(), GTK_RESPONSE_CANCEL);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Save Lossy (?)").as_ptr(), GTK_RESPONSE_NO);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr("Save as UTF-8").as_ptr(), GTK_RESPONSE_YES);
    (app.gtk.gtk_widget_show_all)(dlg);
    let resp = (app.gtk.gtk_dialog_run)(dlg);
    if resp != RESP_NONE {
        (app.gtk.gtk_widget_destroy)(dlg);
    }
    decide_lossy_save_response(resp)
}

/// Prompts and resolves a lossy ANSI save for the active Linux tab, returning `None` on cancel (#205).
pub(crate) unsafe fn resolve_linux_lossy_save(
    app: &mut LinuxApp,
    text: &str,
    orig_encoding: Encoding,
    line_ending: LineEnding,
    initial_bytes: Vec<u8>,
) -> Option<LossySavePlan> {
    let count = count_lossy_ansi_chars(text);
    let choice = prompt_lossy_ansi_save(app, orig_encoding, count);
    let plan = resolve_lossy_save(
        text,
        orig_encoding,
        line_ending,
        choice,
        Some(initial_bytes),
    );
    if plan.is_none() {
        set_status_notice(
            app,
            "Save canceled — switch encoding to UTF-8 to keep Unicode characters.",
        );
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::gtk_ffi::GTK_RESPONSE_DELETE_EVENT;

    #[test]
    fn linux_encoding_eol_about_parity() {
        let all_encodings = [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Ansi,
        ];
        for &enc in &all_encodings {
            let (same, changed, msg) = apply_encoding_change(enc, enc);
            assert_eq!(same, enc);
            assert!(!changed, "same encoding must be an idempotent no-op");
            assert!(msg.contains("already") && msg.contains(enc.display_name()));

            let other = if enc == Encoding::Utf8 {
                Encoding::Utf8Bom
            } else {
                Encoding::Utf8
            };
            let (next, changed2, msg2) = apply_encoding_change(enc, other);
            assert_eq!(next, other);
            assert!(changed2);
            assert!(msg2.contains("set to") && msg2.contains(other.display_name()));
        }

        let all_eols = [LineEnding::Lf, LineEnding::Crlf, LineEnding::Cr];
        for &eol in &all_eols {
            let (same, changed, msg) = apply_line_ending_change(eol, eol);
            assert_eq!(same, eol);
            assert!(!changed, "same line ending must be an idempotent no-op");
            assert!(msg.contains("already") && msg.contains(eol.display_name()));

            let other = if eol == LineEnding::Lf {
                LineEnding::Crlf
            } else {
                LineEnding::Lf
            };
            let (next, changed2, msg2) = apply_line_ending_change(eol, other);
            assert_eq!(next, other);
            assert!(changed2);
            assert!(msg2.contains("set to") && msg2.contains(other.display_name()));
        }

        let std_about = format_about_body("0.8.4", false);
        assert!(std_about.contains("NoteZero 0.8.4"));
        assert!(std_about.contains("19-Format Reader"));
        assert!(std_about.contains("Mode: Standard"));
        assert!(std_about.contains("MIT OR Apache-2.0"));

        let port_about = format_about_body("0.8.4", true);
        assert!(port_about.contains("Mode: Portable (--portable)"));
    }

    #[test]
    fn issue_205_lossy_ansi_save_guard_prevents_silent_data_loss() {
        use notezero::core::encoding::{
            count_lossy_ansi_chars, format_lossy_save_warning, resolve_lossy_save, LossySaveChoice,
        };
        let text = "café €100\n日本語 🚀\nend";
        // '日', '本', '語', '🚀' = 4 non-Windows-1252 chars ('é' and '€' ARE valid CP1252)
        assert_eq!(count_lossy_ansi_chars(text), 4);
        assert_eq!(count_lossy_ansi_chars("café €100\r\nend"), 0);
        let warn = format_lossy_save_warning(Encoding::Ansi, 4);
        assert!(warn.contains("4 Unicode characters"));
        assert!(warn.contains(Encoding::Ansi.display_name()));
        let singular = format_lossy_save_warning(Encoding::Ansi, 1);
        assert!(singular.contains("1 Unicode character "));

        // Cancel preserves original file untouched (returns None)
        assert!(resolve_lossy_save(
            text,
            Encoding::Ansi,
            LineEnding::Crlf,
            LossySaveChoice::Cancel,
            None,
        )
        .is_none());

        // SaveAsUtf8 upgrades encoding and preserves all Unicode characters losslessly
        let Some(utf8_plan) = resolve_lossy_save(
            text,
            Encoding::Ansi,
            LineEnding::Crlf,
            LossySaveChoice::SaveAsUtf8,
            None,
        ) else {
            panic!("SaveAsUtf8 must return a plan");
        };
        assert_eq!(utf8_plan.encoding, Encoding::Utf8);
        assert!(utf8_plan.upgraded_to_utf8);
        assert_eq!(
            String::from_utf8(utf8_plan.bytes).ok().as_deref(),
            Some("café €100\r\n日本語 🚀\r\nend")
        );

        // SaveLossy writes CP1252 explicitly only when user confirms
        let Some(lossy_plan) = resolve_lossy_save(
            text,
            Encoding::Ansi,
            LineEnding::Crlf,
            LossySaveChoice::SaveLossy,
            None,
        ) else {
            panic!("SaveLossy must return a plan");
        };
        assert_eq!(lossy_plan.encoding, Encoding::Ansi);
        assert!(!lossy_plan.upgraded_to_utf8);
        assert_eq!(lossy_plan.bytes, b"caf\xe9 \x80100\r\n??? ?\r\nend");

        // GTK response allow-list: only YES/NO proceed; Cancel/Escape/delete-event/NONE cancel
        assert_eq!(
            decide_lossy_save_response(GTK_RESPONSE_YES),
            LossySaveChoice::SaveAsUtf8
        );
        assert_eq!(
            decide_lossy_save_response(GTK_RESPONSE_NO),
            LossySaveChoice::SaveLossy
        );
        assert_eq!(
            decide_lossy_save_response(GTK_RESPONSE_CANCEL),
            LossySaveChoice::Cancel
        );
        assert_eq!(
            decide_lossy_save_response(GTK_RESPONSE_DELETE_EVENT),
            LossySaveChoice::Cancel
        );
        assert_eq!(
            decide_lossy_save_response(RESP_NONE),
            LossySaveChoice::Cancel
        );
        assert_eq!(decide_lossy_save_response(0), LossySaveChoice::Cancel);
    }
}
