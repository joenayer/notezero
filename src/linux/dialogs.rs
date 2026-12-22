//! Modal GTK 3 dialogs shared by the Linux file actions: file chooser and data-loss confirmation.

use std::ffi::{c_int, CStr};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::linux::gtk_ffi::{
    cstr, GTK_FILE_CHOOSER_ACTION_SAVE, GTK_RESPONSE_ACCEPT, GTK_RESPONSE_CANCEL, GTK_RESPONSE_YES,
};
use crate::linux::LinuxApp;

static CONFIRM_OPEN: AtomicBool = AtomicBool::new(false);

/// `true` while `confirm_data_loss` waits for an answer. `gtk_dialog_run` keeps timers running, so
/// callbacks that reload, open, or replace tabs must wait until the user has answered.
pub(crate) fn confirm_open() -> bool {
    CONFIRM_OPEN.load(Ordering::Relaxed)
}

/// Asks before an action that destroys data. Returns `true` only when the user picks `action`;
/// Cancel has the focus, and Escape or closing the window also cancel.
pub(crate) unsafe fn confirm_data_loss(
    app: &LinuxApp,
    title: &str,
    message: &str,
    action: &str,
) -> bool {
    let dlg = (app.gtk.gtk_dialog_new)();
    (app.gtk.gtk_window_set_title)(dlg, cstr(title).as_ptr());
    (app.gtk.gtk_window_set_transient_for)(dlg, app.window);
    let area = (app.gtk.gtk_dialog_get_content_area)(dlg);
    let lbl = (app.gtk.gtk_label_new)(cstr(message).as_ptr());
    (app.gtk.gtk_box_pack_start)(area, lbl, 1, 1, 14);
    let cancel = (app.gtk.gtk_dialog_add_button)(dlg, cstr("Cancel").as_ptr(), GTK_RESPONSE_CANCEL);
    (app.gtk.gtk_dialog_add_button)(dlg, cstr(action).as_ptr(), GTK_RESPONSE_YES);
    (app.gtk.gtk_widget_show_all)(dlg);
    (app.gtk.gtk_widget_grab_focus)(cancel);
    CONFIRM_OPEN.store(true, Ordering::Relaxed);
    let resp = (app.gtk.gtk_dialog_run)(dlg);
    CONFIRM_OPEN.store(false, Ordering::Relaxed);
    (app.gtk.gtk_widget_destroy)(dlg);
    resp == GTK_RESPONSE_YES
}

impl LinuxApp {
    pub(crate) unsafe fn choose_file(&self, action: c_int, title: &str) -> Option<String> {
        let t = cstr(title);
        let cancel = cstr("Cancel");
        let accept = cstr(if action == GTK_FILE_CHOOSER_ACTION_SAVE {
            "Save"
        } else {
            "Open"
        });
        let dlg = (self.gtk.gtk_file_chooser_dialog_new)(
            t.as_ptr(),
            self.window,
            action,
            cancel.as_ptr(),
            GTK_RESPONSE_CANCEL,
            accept.as_ptr(),
            GTK_RESPONSE_ACCEPT,
            std::ptr::null(),
        );
        let resp = (self.gtk.gtk_dialog_run)(dlg);
        let chosen = if resp == GTK_RESPONSE_ACCEPT {
            let raw = (self.gtk.gtk_file_chooser_get_filename)(dlg);
            if raw.is_null() {
                None
            } else {
                let s = CStr::from_ptr(raw).to_string_lossy().into_owned();
                (self.gtk.g_free)(raw.cast());
                Some(s)
            }
        } else {
            None
        };
        (self.gtk.gtk_widget_destroy)(dlg);
        chosen
    }
}
