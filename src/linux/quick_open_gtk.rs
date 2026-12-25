//! Linux GTK 3 Quick Open (`Ctrl+Alt+O`) fuzzy file launcher backed by `WorkspaceTree`.
//!
//! Pure-Rust dynamic GTK 3 FFI with zero extra crate dependencies and 0 B Win64 PE delta.

use std::ffi::{c_int, c_uint, CStr};
use std::path::PathBuf;

use notezero::core::workspace::WorkspaceEntry;

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_ORIENTATION_VERTICAL, GTK_WINDOW_TOPLEVEL,
};
use crate::linux::reader_interactive::set_status_notice;
use crate::linux::workspace_tree_gtk::{
    destroy_child_widget, ensure_workspace_root, insert_list_label, open_workspace_folder_dialog,
    truncate_utf8, MAX_ROW_NAME_CHARS,
};
use crate::linux::LinuxApp;

const MAX_QUICK_OPEN_RESULTS: usize = 40;
const GDK_KEY_ESCAPE: c_uint = 0xff1b;
const GDK_KEY_UP: c_uint = 0xff52;
const GDK_KEY_DOWN: c_uint = 0xff54;

struct QuickOpenState {
    app: *mut LinuxApp,
    window: GtkWidget,
    entry: GtkWidget,
    list_box: GtkWidget,
    matches: Vec<PathBuf>,
}

/// Formats a Quick Open match showing filename and relative path (when nested).
pub(crate) fn format_quick_open_row(entry: &WorkspaceEntry) -> String {
    let name = truncate_utf8(&entry.name, MAX_ROW_NAME_CHARS);
    if entry.rel_path == entry.name {
        name
    } else {
        format!(
            "{name}  —  {}",
            truncate_utf8(&entry.rel_path, MAX_ROW_NAME_CHARS + 16)
        )
    }
}

/// Moves a list selection index by `delta` within `0..len`, clamping at both bounds.
pub(crate) fn step_selection_index(
    current: Option<usize>,
    len: usize,
    delta: isize,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(raw) = current else {
        return Some(if delta < 0 { len - 1 } else { 0 });
    };
    let cur = raw.min(len - 1);
    let next = if delta < 0 {
        cur.saturating_sub(delta.unsigned_abs())
    } else {
        cur.saturating_add(delta as usize).min(len - 1)
    };
    Some(next)
}

/// Destroys an active Quick Open popup if open (prevents leaks on exit or folder change).
pub(crate) unsafe fn close_quick_open_if_open(app: &mut LinuxApp) {
    if !app.workspace.quick_open_state.is_null() {
        let win = (*(app.workspace.quick_open_state as *const QuickOpenState)).window;
        if !win.is_null() {
            (app.gtk.gtk_widget_destroy)(win);
        }
    }
}

/// Opens or focuses the fuzzy Quick Open modal for the active workspace folder.
pub(crate) unsafe fn open_quick_open_dialog(app: &mut LinuxApp) {
    ensure_workspace_root(app);
    if app.workspace.tree.is_empty() {
        open_workspace_folder_dialog(app);
        if app.workspace.tree.is_empty() {
            return;
        }
    }
    if !app.workspace.quick_open_state.is_null() {
        let state = &*(app.workspace.quick_open_state as *const QuickOpenState);
        (app.gtk.gtk_window_present)(state.window);
        (app.gtk.gtk_widget_grab_focus)(state.entry);
        return;
    }

    let win = (app.gtk.gtk_window_new)(GTK_WINDOW_TOPLEVEL);
    let title = format!("Quick Open — {}", app.workspace.tree.root_name());
    (app.gtk.gtk_window_set_title)(win, cstr(&title).as_ptr());
    (app.gtk.gtk_window_set_default_size)(win, 540, 420);
    (app.gtk.gtk_window_set_transient_for)(win, app.window);
    (app.gtk.gtk_window_set_destroy_with_parent)(win, 1);

    let vbox = (app.gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 6);
    (app.gtk.gtk_container_add)(win, vbox);
    let entry = (app.gtk.gtk_entry_new)();
    (app.gtk.gtk_entry_set_placeholder_text)(entry, cstr("Type a filename or path…").as_ptr());
    app.gtk.set_accessible_name(entry, "Quick Open Filter");
    (app.gtk.gtk_box_pack_start)(vbox, entry, 0, 0, 4);

    let scroll = (app.gtk.gtk_scrolled_window_new)(std::ptr::null_mut(), std::ptr::null_mut());
    let list_box = (app.gtk.gtk_list_box_new)();
    app.gtk.set_accessible_name(list_box, "Quick Open Results");
    (app.gtk.gtk_container_add)(scroll, list_box);
    (app.gtk.gtk_box_pack_start)(vbox, scroll, 1, 1, 0);

    let mut state = Box::new(QuickOpenState {
        app: app as *mut LinuxApp,
        window: win,
        entry,
        list_box,
        matches: Vec::new(),
    });
    populate_quick_open(&mut state, "");
    let state_ptr: GPointer = Box::into_raw(state).cast();
    app.workspace.quick_open_state = state_ptr;

    type C2 = unsafe extern "C" fn(GPointer, GPointer);
    type C3 = unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int;
    type CR = unsafe extern "C" fn(GPointer, GPointer, GPointer);
    let cb2 = |f: C2| -> GCallback { std::mem::transmute::<C2, GCallback>(f) };
    let cb_row = std::mem::transmute::<CR, GCallback>(on_quick_open_row_activated);
    let cb_key = std::mem::transmute::<C3, GCallback>(on_quick_open_key_press);
    app.gtk
        .connect(entry, "changed", cb2(on_quick_open_changed), state_ptr);
    app.gtk
        .connect(entry, "activate", cb2(on_quick_open_activate), state_ptr);
    app.gtk
        .connect(win, "destroy", cb2(on_quick_open_destroy), state_ptr);
    app.gtk
        .connect(list_box, "row-activated", cb_row, state_ptr);
    app.gtk.connect(win, "key-press-event", cb_key, state_ptr);
    (app.gtk.gtk_widget_show_all)(win);
    (app.gtk.gtk_widget_grab_focus)(entry);
}

unsafe fn select_quick_open_row(gtk: &GtkLib, list_box: GtkWidget, idx: usize) {
    let row = (gtk.gtk_list_box_get_row_at_index)(list_box, idx as c_int);
    if !row.is_null() {
        (gtk.gtk_list_box_select_row)(list_box, row);
    }
}

unsafe fn populate_quick_open(state: &mut QuickOpenState, query: &str) {
    let app = &*state.app;
    let gtk_ptr = std::ptr::from_ref(&app.gtk).cast_mut().cast();
    (app.gtk.gtk_container_foreach)(state.list_box, destroy_child_widget, gtk_ptr);
    state.matches.clear();
    for entry in app
        .workspace
        .tree
        .fuzzy_search_files(query, MAX_QUICK_OPEN_RESULTS)
    {
        state.matches.push(entry.full_path.clone());
        insert_list_label(&app.gtk, state.list_box, &format_quick_open_row(entry));
    }
    if state.matches.is_empty() {
        insert_list_label(&app.gtk, state.list_box, "(No matching files)");
    }
    (app.gtk.gtk_widget_show_all)(state.list_box);
    if !state.matches.is_empty() {
        select_quick_open_row(&app.gtk, state.list_box, 0);
    }
}

unsafe fn open_quick_open_target_and_close(state_ptr: *mut QuickOpenState, path: PathBuf) {
    let (app_ptr, win) = ((*state_ptr).app, (*state_ptr).window);
    if !app_ptr.is_null() && !win.is_null() {
        ((*app_ptr).gtk.gtk_widget_destroy)(win);
    }
    if !app_ptr.is_null() {
        let app = &mut *app_ptr;
        match path.to_str() {
            Some(p) => app.open_path(p),
            None => set_status_notice(app, "Workspace: non-UTF-8 file path cannot be opened"),
        }
    }
}

unsafe extern "C" fn on_quick_open_changed(_entry: GPointer, data: GPointer) {
    let s = data as *mut QuickOpenState;
    if s.is_null() || (*s).app.is_null() {
        return;
    }
    let state = &mut *s;
    let raw = ((*(state.app)).gtk.gtk_entry_get_text)(state.entry);
    let query = if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    };
    populate_quick_open(state, &query);
}

unsafe fn open_quick_open_index(state_ptr: *mut QuickOpenState, idx: usize) {
    if state_ptr.is_null() {
        return;
    }
    let path_opt = (&*state_ptr).matches.get(idx).cloned();
    if let Some(path) = path_opt {
        open_quick_open_target_and_close(state_ptr, path);
    }
}

unsafe extern "C" fn on_quick_open_activate(_entry: GPointer, data: GPointer) {
    let s = data as *mut QuickOpenState;
    if s.is_null() || (*s).app.is_null() {
        return;
    }
    let gtk = &(*(*s).app).gtk;
    let sel = (gtk.gtk_list_box_get_selected_row)((*s).list_box);
    let idx = if sel.is_null() {
        0
    } else {
        (gtk.gtk_list_box_row_get_index)(sel).max(0) as usize
    };
    open_quick_open_index(s, idx);
}

unsafe extern "C" fn on_quick_open_row_activated(_lb: GPointer, row: GPointer, data: GPointer) {
    let s = data as *mut QuickOpenState;
    if row.is_null() || s.is_null() || (*s).app.is_null() {
        return;
    }
    let idx = ((*(*s).app).gtk.gtk_list_box_row_get_index)(row);
    if idx >= 0 {
        open_quick_open_index(s, idx as usize);
    }
}

unsafe extern "C" fn on_quick_open_key_press(_w: GPointer, ev: GPointer, data: GPointer) -> c_int {
    let s = data as *mut QuickOpenState;
    if ev.is_null() || s.is_null() || (*s).app.is_null() || (*s).window.is_null() {
        return 0;
    }
    let gtk = &(*(*s).app).gtk;
    let mut keyval: c_uint = 0;
    (gtk.gdk_event_get_keyval)(ev, &mut keyval);
    if keyval == GDK_KEY_ESCAPE {
        (gtk.gtk_widget_destroy)((*s).window);
        return 1;
    }
    let delta = match keyval {
        GDK_KEY_UP => -1,
        GDK_KEY_DOWN => 1,
        _ => return 0,
    };
    let sel = (gtk.gtk_list_box_get_selected_row)((*s).list_box);
    let cur = if sel.is_null() {
        None
    } else {
        usize::try_from((gtk.gtk_list_box_row_get_index)(sel)).ok()
    };
    if let Some(next) = step_selection_index(cur, (&*s).matches.len(), delta) {
        select_quick_open_row(gtk, (*s).list_box, next);
    }
    1
}

unsafe extern "C" fn on_quick_open_destroy(_w: GPointer, data: GPointer) {
    if data.is_null() {
        return;
    }
    let boxed: Box<QuickOpenState> = Box::from_raw(data as *mut QuickOpenState);
    if !boxed.app.is_null() && (*boxed.app).workspace.quick_open_state == data {
        (*boxed.app).workspace.quick_open_state = std::ptr::null_mut();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_open_format_and_step_selection_cover_bounds() {
        let entry = |name: &str, rel: &str| WorkspaceEntry {
            name: name.into(),
            rel_path: rel.into(),
            full_path: PathBuf::from("/tmp/x"),
            is_dir: false,
            depth: 0,
        };
        assert_eq!(
            format_quick_open_row(&entry("main.rs", "src/main.rs")),
            "main.rs  —  src/main.rs"
        );
        assert_eq!(
            format_quick_open_row(&entry("README.md", "README.md")),
            "README.md"
        );
        assert_eq!(step_selection_index(None, 0, 1), None);
        assert_eq!(step_selection_index(None, 5, 1), Some(0));
        assert_eq!(step_selection_index(Some(0), 5, -1), Some(0));
        assert_eq!(step_selection_index(Some(0), 5, 1), Some(1));
        assert_eq!(step_selection_index(Some(4), 5, 1), Some(4));
        assert_eq!(step_selection_index(Some(2), 5, -1), Some(1));
    }
}
