//! GTK 3 signal callbacks for the Linux Command Palette.

use std::ffi::{c_int, c_uint, CStr};

use crate::linux::gtk_ffi::{GPointer, GtkLib, GtkWidget};

use super::{populate_palette, run_action_and_close, PaletteState};

const GDK_KEY_ESCAPE: c_uint = 0xff1b;

pub(super) unsafe extern "C" fn destroy_child_widget(child: GtkWidget, gtk_ptr: GPointer) {
    if child.is_null() || gtk_ptr.is_null() {
        return;
    }
    let gtk = &*(gtk_ptr as *const GtkLib);
    (gtk.gtk_widget_destroy)(child);
}

pub(super) unsafe extern "C" fn on_palette_changed(_entry: GPointer, data: GPointer) {
    if data.is_null() {
        return;
    }
    let state = &mut *(data as *mut PaletteState);
    if state.app.is_null() {
        return;
    }
    let raw = ((*(state.app)).gtk.gtk_entry_get_text)(state.entry);
    let query = if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    };
    populate_palette(state, &query);
}

pub(super) unsafe extern "C" fn on_palette_activate(_entry: GPointer, data: GPointer) {
    let s = data as *mut PaletteState;
    if s.is_null() || (*s).app.is_null() {
        return;
    }
    let gtk = &(*(*s).app).gtk;
    let sel = (gtk.gtk_list_box_get_selected_row)((*s).list_box);
    let idx = if sel.is_null() {
        Some(0)
    } else {
        usize::try_from((gtk.gtk_list_box_row_get_index)(sel)).ok()
    };
    if let Some(action) = idx.and_then(|i| (&*s).filtered.get(i).cloned()) {
        run_action_and_close(s, action);
    }
}

pub(super) unsafe extern "C" fn on_palette_row_activated(
    _lb: GPointer,
    row: GPointer,
    data: GPointer,
) {
    let s = data as *mut PaletteState;
    if row.is_null() || s.is_null() || (*s).app.is_null() {
        return;
    }
    let idx = ((*(*s).app).gtk.gtk_list_box_row_get_index)(row);
    if let Some(action) = usize::try_from(idx)
        .ok()
        .and_then(|i| (&*s).filtered.get(i).cloned())
    {
        run_action_and_close(s, action);
    }
}

pub(super) unsafe extern "C" fn on_palette_key_press(
    _w: GPointer,
    ev: GPointer,
    data: GPointer,
) -> c_int {
    let state_ptr = data as *mut PaletteState;
    if ev.is_null() || state_ptr.is_null() {
        return 0;
    }
    let app_ptr = (*state_ptr).app;
    let window = (*state_ptr).window;
    if app_ptr.is_null() || window.is_null() {
        return 0;
    }
    let mut keyval: c_uint = 0;
    ((*app_ptr).gtk.gdk_event_get_keyval)(ev, &mut keyval);
    if keyval == GDK_KEY_ESCAPE {
        ((*app_ptr).gtk.gtk_widget_destroy)(window);
        return 1;
    }
    0
}

pub(super) unsafe extern "C" fn on_palette_destroy(_w: GPointer, data: GPointer) {
    if data.is_null() {
        return;
    }
    let boxed: Box<PaletteState> = Box::from_raw(data as *mut PaletteState);
    if !boxed.app.is_null() && (*boxed.app).palette_state == data {
        (*boxed.app).palette_state = std::ptr::null_mut();
    }
}
