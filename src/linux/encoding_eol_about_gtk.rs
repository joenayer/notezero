//! Linux GTK 3 parity for direct Encoding selection (UTF-8, UTF-8 with BOM, UTF-16 LE, UTF-16 BE,
//! ANSI), direct Line Ending selection (Unix LF, Windows CRLF, Macintosh CR), and Help: About NoteZero.

use std::ffi::c_int;
use std::sync::atomic::{AtomicBool, Ordering};

use notezero::core::encoding::{Encoding, LineEnding};

use crate::linux::gtk_ffi::{cstr, GPointer, GtkLib};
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
