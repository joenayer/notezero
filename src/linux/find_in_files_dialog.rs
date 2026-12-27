//! Non-blocking Linux GTK 3 Find-in-Files dialog (`Ctrl+Shift+F`) backed by a background
//! `std::thread` running `search_directory_cancellable`, polled on the GTK main loop via
//! `g_timeout_add` with clean `g_source_remove` + `AtomicBool` cancellation on teardown.

use std::ffi::{c_int, c_uint, CStr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;

use notezero::core::find_in_files::{
    search_directory_cancellable, validate_search_query, FileMatch, FindInFilesOptions,
    FindInFilesSummary,
};
use notezero::core::search::{SearchMode, SearchOptions};

use crate::linux::gtk_ffi::{
    cstr, GCallback, GPointer, GtkTextIter, GtkWidget, GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER,
    GTK_ORIENTATION_HORIZONTAL, GTK_ORIENTATION_VERTICAL, GTK_WINDOW_TOPLEVEL,
};
use crate::linux::LinuxApp;

const GDK_KEY_ESCAPE: c_uint = 0xff1b;
pub(crate) const MAX_DISPLAY_RESULTS: usize = 500;

struct WorkerResult {
    generation: u64,
    summary: FindInFilesSummary,
}

pub(crate) struct FindFilesState {
    pub(crate) app: *mut LinuxApp,
    window: GtkWidget,
    pub(crate) query_entry: GtkWidget,
    pub(crate) replace_entry: GtkWidget,
    pub(crate) folder_entry: GtkWidget,
    pub(crate) include_entry: GtkWidget,
    pub(crate) exclude_entry: GtkWidget,
    pub(crate) chk_case: GtkWidget,
    pub(crate) chk_word: GtkWidget,
    pub(crate) chk_regex: GtkWidget,
    search_btn: GtkWidget,
    pub(crate) replace_btn: GtkWidget,
    pub(crate) status_lbl: GtkWidget,
    pub(crate) list_box: GtkWidget,
    results: Vec<FileMatch>,
    pub(crate) armed_replace_sig: Option<String>,
    generation: u64,
    active_cancel: Option<Arc<AtomicBool>>,
    receiver: Option<Receiver<WorkerResult>>,
    poll_source_id: c_uint,
}

/// Opens (or focuses if already open) the non-blocking Find-in-Files dialog.
pub(crate) unsafe fn open_dialog(app: &mut LinuxApp) {
    if !app.find_files_state.is_null() {
        let state = &*(app.find_files_state as *const FindFilesState);
        (app.gtk.gtk_window_present)(state.window);
        (app.gtk.gtk_widget_grab_focus)(state.query_entry);
        return;
    }

    let app_ptr: *mut LinuxApp = app;
    let default_dir = default_search_folder(app);
    let gtk = &(*app_ptr).gtk;
    let window = (gtk.gtk_window_new)(GTK_WINDOW_TOPLEVEL);
    (gtk.gtk_window_set_title)(window, cstr("Find in Files — NoteZero").as_ptr());
    (gtk.gtk_window_set_default_size)(window, 780, 540);
    (gtk.gtk_window_set_transient_for)(window, (*app_ptr).window);
    (gtk.gtk_window_set_destroy_with_parent)(window, 1);

    let root = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 8);
    (gtk.gtk_container_add)(window, root);

    let row1 = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let query_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(query_entry, "Search Query");
    (gtk.gtk_entry_set_placeholder_text)(query_entry, cstr("Search text or regex…").as_ptr());
    let search_btn = (gtk.gtk_button_new_with_label)(cstr("Search").as_ptr());
    (gtk.gtk_box_pack_start)(row1, query_entry, 1, 1, 8);
    (gtk.gtk_box_pack_start)(row1, search_btn, 0, 0, 8);
    (gtk.gtk_box_pack_start)(root, row1, 0, 0, 4);

    let row_rep = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let replace_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(replace_entry, "Replace With");
    (gtk.gtk_entry_set_placeholder_text)(replace_entry, cstr("Replace with…").as_ptr());
    let replace_btn = (gtk.gtk_button_new_with_label)(cstr("Replace in Files").as_ptr());
    (gtk.gtk_box_pack_start)(row_rep, replace_entry, 1, 1, 8);
    (gtk.gtk_box_pack_start)(row_rep, replace_btn, 0, 0, 8);
    (gtk.gtk_box_pack_start)(root, row_rep, 0, 0, 2);

    let row2 = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let folder_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(folder_entry, "Search Folder");
    (gtk.gtk_entry_set_placeholder_text)(folder_entry, cstr("Folder path…").as_ptr());
    (gtk.gtk_entry_set_text)(folder_entry, cstr(&default_dir).as_ptr());
    let browse_btn = (gtk.gtk_button_new_with_label)(cstr("Browse…").as_ptr());
    (gtk.gtk_box_pack_start)(row2, folder_entry, 1, 1, 8);
    (gtk.gtk_box_pack_start)(row2, browse_btn, 0, 0, 8);
    (gtk.gtk_box_pack_start)(root, row2, 0, 0, 2);

    let row3 = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
    let include_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(include_entry, "Include Globs");
    (gtk.gtk_entry_set_placeholder_text)(
        include_entry,
        cstr("Include globs (e.g. *.rs, *.md)").as_ptr(),
    );
    let exclude_entry = (gtk.gtk_entry_new)();
    gtk.set_accessible_name(exclude_entry, "Exclude Globs");
    (gtk.gtk_entry_set_placeholder_text)(
        exclude_entry,
        cstr("Exclude globs (e.g. target/**)").as_ptr(),
    );
    (gtk.gtk_box_pack_start)(row3, include_entry, 1, 1, 8);
    (gtk.gtk_box_pack_start)(row3, exclude_entry, 1, 1, 8);
    (gtk.gtk_box_pack_start)(root, row3, 0, 0, 2);

    let row4 = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 10);
    let chk_case = (gtk.gtk_check_button_new_with_label)(cstr("Match case").as_ptr());
    let chk_word = (gtk.gtk_check_button_new_with_label)(cstr("Whole word").as_ptr());
    let chk_regex = (gtk.gtk_check_button_new_with_label)(cstr("Regex").as_ptr());
    (gtk.gtk_box_pack_start)(row4, chk_case, 0, 0, 8);
    (gtk.gtk_box_pack_start)(row4, chk_word, 0, 0, 4);
    (gtk.gtk_box_pack_start)(row4, chk_regex, 0, 0, 4);
    (gtk.gtk_box_pack_start)(root, row4, 0, 0, 2);

    let status_lbl = (gtk.gtk_label_new)(
        cstr("Enter a query and press Enter or click Search (Esc to close).").as_ptr(),
    );
    (gtk.gtk_label_set_xalign)(status_lbl, 0.0);
    (gtk.gtk_box_pack_start)(root, status_lbl, 0, 0, 4);

    let scroll = (gtk.gtk_scrolled_window_new)(std::ptr::null_mut(), std::ptr::null_mut());
    let list_box = (gtk.gtk_list_box_new)();
    gtk.set_accessible_name(list_box, "Search Results");
    (gtk.gtk_container_add)(scroll, list_box);
    (gtk.gtk_box_pack_start)(root, scroll, 1, 1, 4);

    let footer = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 8);
    let open_btn = (gtk.gtk_button_new_with_label)(cstr("Open Match").as_ptr());
    let close_btn = (gtk.gtk_button_new_with_label)(cstr("Close").as_ptr());
    (gtk.gtk_box_pack_end)(footer, close_btn, 0, 0, 8);
    (gtk.gtk_box_pack_end)(footer, open_btn, 0, 0, 4);
    (gtk.gtk_box_pack_start)(root, footer, 0, 0, 6);

    let state = Box::new(FindFilesState {
        app: app_ptr,
        window,
        query_entry,
        replace_entry,
        folder_entry,
        include_entry,
        exclude_entry,
        chk_case,
        chk_word,
        chk_regex,
        search_btn,
        replace_btn,
        status_lbl,
        list_box,
        results: Vec::new(),
        armed_replace_sig: None,
        generation: 0,
        active_cancel: None,
        receiver: None,
        poll_source_id: 0,
    });
    let state_ptr: GPointer = Box::into_raw(state).cast();
    (*app_ptr).find_files_state = state_ptr;

    let cb2 = |f: unsafe extern "C" fn(GPointer, GPointer)| -> GCallback {
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(f)
    };
    gtk.connect(window, "destroy", cb2(on_destroy), state_ptr);
    gtk.connect(
        window,
        "key-press-event",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int, GCallback>(
            on_key_press,
        ),
        state_ptr,
    );
    gtk.connect(search_btn, "clicked", cb2(on_search_or_cancel), state_ptr);
    gtk.connect(
        replace_btn,
        "clicked",
        cb2(crate::linux::replace_in_files_gtk::on_replace_in_files),
        state_ptr,
    );
    gtk.connect(query_entry, "activate", cb2(on_search_activate), state_ptr);
    gtk.connect(folder_entry, "activate", cb2(on_search_activate), state_ptr);
    gtk.connect(browse_btn, "clicked", cb2(on_browse_folder), state_ptr);
    gtk.connect(open_btn, "clicked", cb2(on_open_selected), state_ptr);
    gtk.connect(close_btn, "clicked", cb2(on_close_clicked), state_ptr);
    gtk.connect(
        list_box,
        "row-activated",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, GPointer), GCallback>(
            on_row_activated,
        ),
        state_ptr,
    );

    (gtk.gtk_widget_show_all)(window);
    (gtk.gtk_widget_grab_focus)(query_entry);
}

unsafe fn default_search_folder(app: &LinuxApp) -> String {
    if let Some(idx) = app.active_index() {
        if let Some(ref p) = app.tabs[idx].path {
            if let Some(parent) = Path::new(p).parent() {
                if let Some(s) = parent.to_str() {
                    return s.to_owned();
                }
            }
        }
    }
    std::env::current_dir()
        .ok()
        .and_then(|d| d.to_str().map(str::to_owned))
        .unwrap_or_else(|| ".".to_owned())
}

pub(crate) unsafe fn read_entry(app: &LinuxApp, entry: GtkWidget) -> String {
    let raw = (app.gtk.gtk_entry_get_text)(entry);
    if raw.is_null() {
        String::new()
    } else {
        CStr::from_ptr(raw).to_string_lossy().into_owned()
    }
}

unsafe extern "C" fn destroy_child_widget(child: GtkWidget, gtk_ptr: GPointer) {
    let gtk = &*(gtk_ptr as *const crate::linux::gtk_ffi::GtkLib);
    (gtk.gtk_widget_destroy)(child);
}

pub(crate) unsafe fn clear_list_box(state: &mut FindFilesState) {
    let app = &*state.app;
    let gtk_ptr: GPointer = (&app.gtk as *const crate::linux::gtk_ffi::GtkLib)
        .cast_mut()
        .cast();
    (app.gtk.gtk_container_foreach)(state.list_box, destroy_child_widget, gtk_ptr);
    state.results.clear();
}

pub(crate) unsafe fn cancel_active_search(state: &mut FindFilesState) {
    if let Some(flag) = state.active_cancel.take() {
        flag.store(true, Ordering::Relaxed);
    }
    state.receiver = None;
    let app = &*state.app;
    if state.poll_source_id != 0 {
        (app.gtk.g_source_remove)(state.poll_source_id);
        state.poll_source_id = 0;
    }
    (app.gtk.gtk_button_set_label)(state.search_btn, cstr("Search").as_ptr());
}

unsafe fn start_search(state: &mut FindFilesState, state_ptr: GPointer) {
    let app = &*state.app;
    let query = read_entry(app, state.query_entry);
    if query.is_empty() {
        (app.gtk.gtk_label_set_text)(
            state.status_lbl,
            cstr("Enter a search query first.").as_ptr(),
        );
        return;
    }
    let folder = read_entry(app, state.folder_entry);
    let root = PathBuf::from(if folder.trim().is_empty() {
        "."
    } else {
        folder.trim()
    });
    if !root.exists() {
        (app.gtk.gtk_label_set_text)(
            state.status_lbl,
            cstr(&format!("Folder does not exist: {}", root.display())).as_ptr(),
        );
        return;
    }

    cancel_active_search(state);
    state.armed_replace_sig = None;
    (app.gtk.gtk_button_set_label)(state.replace_btn, cstr("Replace in Files").as_ptr());
    clear_list_box(state);

    let mut opts = FindInFilesOptions::new(root, &query);
    opts.include_globs = read_entry(app, state.include_entry);
    opts.exclude_globs = read_entry(app, state.exclude_entry);
    opts.search_opts = SearchOptions {
        case_sensitive: (app.gtk.gtk_toggle_button_get_active)(state.chk_case) != 0,
        whole_word: (app.gtk.gtk_toggle_button_get_active)(state.chk_word) != 0,
        wrap_around: true,
    };
    opts.mode = if (app.gtk.gtk_toggle_button_get_active)(state.chk_regex) != 0 {
        SearchMode::Regex
    } else {
        SearchMode::Normal
    };
    if let Err(err) = validate_search_query(&opts) {
        (app.gtk.gtk_label_set_text)(state.status_lbl, cstr(err).as_ptr());
        return;
    }

    let open_buffers: Vec<(PathBuf, String)> = app
        .tabs
        .iter()
        .filter_map(|t| {
            let p = t.path.as_ref()?;
            let text = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, t);
            Some((PathBuf::from(p), text))
        })
        .collect();

    state.generation = state.generation.wrapping_add(1);
    let generation = state.generation;
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);
    let (tx, rx) = mpsc::channel();

    std::thread::spawn(move || {
        let summary = search_directory_cancellable(&opts, &open_buffers, &cancel_worker);
        let _ = tx.send(WorkerResult {
            generation,
            summary,
        });
    });

    state.active_cancel = Some(cancel);
    state.receiver = Some(rx);
    (app.gtk.gtk_button_set_label)(state.search_btn, cstr("Cancel").as_ptr());
    (app.gtk.gtk_label_set_text)(state.status_lbl, cstr("Searching…").as_ptr());
    state.poll_source_id = (app.gtk.g_timeout_add)(50, on_poll_worker, state_ptr);
}

unsafe extern "C" fn on_poll_worker(data: GPointer) -> c_int {
    let state = &mut *(data as *mut FindFilesState);
    let Some(ref rx) = state.receiver else {
        state.poll_source_id = 0;
        return 0;
    };
    match rx.try_recv() {
        Ok(res) => {
            state.receiver = None;
            state.active_cancel = None;
            state.poll_source_id = 0;
            let app = &*state.app;
            (app.gtk.gtk_button_set_label)(state.search_btn, cstr("Search").as_ptr());
            if res.generation == state.generation {
                populate_results(state, res.summary);
            }
            0
        }
        Err(TryRecvError::Empty) => 1,
        Err(TryRecvError::Disconnected) => {
            state.receiver = None;
            state.active_cancel = None;
            state.poll_source_id = 0;
            let app = &*state.app;
            (app.gtk.gtk_button_set_label)(state.search_btn, cstr("Search").as_ptr());
            (app.gtk.gtk_label_set_text)(state.status_lbl, cstr("Search cancelled.").as_ptr());
            0
        }
    }
}

unsafe fn populate_results(state: &mut FindFilesState, summary: FindInFilesSummary) {
    clear_list_box(state);
    let app = &*state.app;
    let total = summary.matches.len();
    let shown = total.min(MAX_DISPLAY_RESULTS);
    for m in summary.matches.iter().take(shown) {
        let line_trim = m.line_text.trim();
        let preview = format!(
            "{}:{}:{}: {line_trim}",
            m.rel_path, m.line_1based, m.col_1based
        );
        let lbl = (app.gtk.gtk_label_new)(cstr(&preview).as_ptr());
        (app.gtk.gtk_label_set_xalign)(lbl, 0.0);
        (app.gtk.gtk_list_box_insert)(state.list_box, lbl, -1);
    }
    state.results = summary.matches.into_iter().take(shown).collect();
    (app.gtk.gtk_widget_show_all)(state.list_box);

    let suffix = if summary.cancelled {
        " (cancelled)"
    } else if summary.truncated || total > shown {
        " (truncated)"
    } else {
        ""
    };
    let msg = format!(
        "{total} match(es) across {} of {} file(s){suffix}",
        summary.files_matched, summary.files_searched
    );
    (app.gtk.gtk_label_set_text)(state.status_lbl, cstr(&msg).as_ptr());
}

unsafe fn jump_to_result(state: &FindFilesState, row_idx: usize) {
    let Some(m) = state.results.get(row_idx) else {
        return;
    };
    let app = &mut *state.app;
    let target_str = m.path.to_string_lossy().into_owned();
    let tab_idx = if let Some(existing) = app
        .tabs
        .iter()
        .position(|t| t.path.as_deref() == Some(target_str.as_str()))
    {
        (app.gtk.gtk_notebook_set_current_page)(app.notebook, existing as c_int);
        existing
    } else {
        app.open_path(&target_str);
        match app.active_index() {
            Some(i) => i,
            None => return,
        }
    };

    if !app.tabs[tab_idx].fold.collapsed_lines().is_empty() {
        app.tabs[tab_idx].fold.unfold_all();
        crate::linux::fold_gutter_gtk::reload_projected_buffer(app, tab_idx);
    }
    let src_view = app.tabs[tab_idx].src_view;
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(src_view);
    let text = crate::linux::fold_gutter_gtk::tab_full_text(&app.gtk, &app.tabs[tab_idx]);
    let mut char_start = 0usize;
    let mut cur_line = 1usize;
    for ch in text.chars() {
        if cur_line == m.line_1based {
            break;
        }
        char_start += 1;
        if ch == '\n' {
            cur_line += 1;
        }
    }
    char_start += m.col_1based.saturating_sub(1);
    let match_chars = m
        .line_text
        .get(m.match_start_in_line..m.match_start_in_line.saturating_add(m.match_len))
        .map_or(1, |s| s.chars().count())
        .max(1);
    let char_end = char_start + match_chars;

    let mut s_it = GtkTextIter::zeroed();
    let mut e_it = GtkTextIter::zeroed();
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut s_it, char_start as c_int);
    (app.gtk.gtk_text_buffer_get_iter_at_offset)(src_buf, &mut e_it, char_end as c_int);
    (app.gtk.gtk_text_buffer_select_range)(src_buf, &s_it, &e_it);
    (app.gtk.gtk_text_view_scroll_to_iter)(src_view, &mut s_it, 0.15, 0, 0.0, 0.5);
    (app.gtk.gtk_widget_grab_focus)(src_view);
    (app.gtk.gtk_window_present)(app.window);
}

unsafe extern "C" fn on_search_or_cancel(_w: GPointer, data: GPointer) {
    let state = &mut *(data as *mut FindFilesState);
    if state.active_cancel.is_some() {
        cancel_active_search(state);
        let app = &*state.app;
        (app.gtk.gtk_label_set_text)(state.status_lbl, cstr("Search cancelled.").as_ptr());
    } else {
        start_search(state, data);
    }
}

unsafe extern "C" fn on_search_activate(_w: GPointer, data: GPointer) {
    let state = &mut *(data as *mut FindFilesState);
    start_search(state, data);
}

unsafe extern "C" fn on_browse_folder(_w: GPointer, data: GPointer) {
    let state = &mut *(data as *mut FindFilesState);
    let app = &*state.app;
    if let Some(dir) = app.choose_file(GTK_FILE_CHOOSER_ACTION_SELECT_FOLDER, "Select Folder") {
        (app.gtk.gtk_entry_set_text)(state.folder_entry, cstr(&dir).as_ptr());
    }
}

unsafe extern "C" fn on_row_activated(_lb: GPointer, row: GPointer, data: GPointer) {
    let state = &*(data as *const FindFilesState);
    let app = &*state.app;
    let idx = (app.gtk.gtk_list_box_row_get_index)(row);
    if idx >= 0 {
        jump_to_result(state, idx as usize);
    }
}

unsafe extern "C" fn on_open_selected(_w: GPointer, data: GPointer) {
    let state = &*(data as *const FindFilesState);
    let app = &*state.app;
    let row = (app.gtk.gtk_list_box_get_selected_row)(state.list_box);
    if !row.is_null() {
        let idx = (app.gtk.gtk_list_box_row_get_index)(row);
        if idx >= 0 {
            jump_to_result(state, idx as usize);
        }
    }
}

unsafe extern "C" fn on_close_clicked(_w: GPointer, data: GPointer) {
    let state = &*(data as *const FindFilesState);
    let app = &*state.app;
    (app.gtk.gtk_widget_destroy)(state.window);
}

unsafe extern "C" fn on_key_press(_w: GPointer, ev: GPointer, data: GPointer) -> c_int {
    let state = &*(data as *const FindFilesState);
    let app = &*state.app;
    let mut keyval: c_uint = 0;
    (app.gtk.gdk_event_get_keyval)(ev, &mut keyval);
    if keyval == GDK_KEY_ESCAPE {
        (app.gtk.gtk_widget_destroy)(state.window);
        return 1;
    }
    0
}

unsafe extern "C" fn on_destroy(_w: GPointer, data: GPointer) {
    let mut state = Box::from_raw(data as *mut FindFilesState);
    if let Some(flag) = state.active_cancel.take() {
        flag.store(true, Ordering::Relaxed);
    }
    state.receiver = None;
    if !state.app.is_null() {
        if state.poll_source_id != 0 {
            ((*state.app).gtk.g_source_remove)(state.poll_source_id);
            state.poll_source_id = 0;
        }
        (*state.app).find_files_state = std::ptr::null_mut();
    }
}
