//! Tab construction, file-open read-only classification, window/header plumbing, and timer callbacks extracted from `mod.rs`.

use super::{
    actions, find_bar,
    gtk_ffi::{
        cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_ORIENTATION_HORIZONTAL,
        GTK_WINDOW_TOPLEVEL, GTK_WRAP_WORD,
    },
    large_file_gtk, outline_and_bookmarks_gtk, reader_interactive,
    single_instance::IpcServer,
    watch_and_compare_gtk, LinuxApp, LinuxTab,
};
use notezero::core::{
    encoding::{Encoding, LineEnding, TextStats},
    reader::DocFormat,
    reader_cache::IncrementalReaderCache,
};
use std::ffi::c_int;
use std::path::Path;

pub(crate) struct RawTabViews {
    pub(crate) paned: GtkWidget,
    pub(crate) src_scroll: GtkWidget,
    pub(crate) rdr_scroll: GtkWidget,
    pub(crate) src_view: GtkWidget,
    pub(crate) rdr_view: GtkWidget,
}

pub(crate) struct TabInitSpec {
    pub(crate) path: Option<String>,
    pub(crate) title: String,
    pub(crate) encoding: Encoding,
    pub(crate) line_ending: LineEnding,
    pub(crate) format: DocFormat,
    pub(crate) stats: TextStats,
}

impl TabInitSpec {
    pub(crate) fn new(
        path: Option<String>,
        title: String,
        encoding: Encoding,
        line_ending: LineEnding,
        format: DocFormat,
        stats: TextStats,
    ) -> Self {
        Self {
            path,
            title,
            encoding,
            line_ending,
            format,
            stats,
        }
    }
}

pub(crate) fn tab_title_from_path(path: Option<&str>) -> String {
    path.and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled")
        .to_owned()
}

pub(crate) fn classify_open_read_only(
    text: &str,
    base_ro: bool,
    fs_ro: bool,
    is_onenote: bool,
) -> (bool, Option<String>) {
    let nul_count = text.as_bytes().iter().filter(|&&b| b == 0).count();
    if nul_count > 0 {
        (
            true,
            Some(format!(
                "Opened read-only: replaced {nul_count} embedded NUL byte(s) — Save As to write copy."
            )),
        )
    } else if fs_ro && !is_onenote {
        (
            true,
            Some("Opened read-only (file permissions) — Save As to write copy.".to_owned()),
        )
    } else {
        (base_ro, None)
    }
}

pub(crate) unsafe fn create_tab_views(
    gtk: &GtkLib,
    word_wrap: bool,
    text_len: usize,
) -> RawTabViews {
    let paned = (gtk.gtk_paned_new)(GTK_ORIENTATION_HORIZONTAL);
    let null = std::ptr::null_mut();
    let src_scroll = (gtk.gtk_scrolled_window_new)(null, null);
    let rdr_scroll = (gtk.gtk_scrolled_window_new)(null, null);
    let src_view = (gtk.gtk_text_view_new)();
    large_file_gtk::configure_source_view(gtk, src_view, word_wrap, text_len);
    (gtk.gtk_container_add)(src_scroll, src_view);
    let rdr_view = (gtk.gtk_text_view_new)();
    (gtk.gtk_text_view_set_editable)(rdr_view, 0);
    (gtk.gtk_text_view_set_wrap_mode)(rdr_view, GTK_WRAP_WORD);
    reader_interactive::configure_reader_view(gtk, rdr_view);
    (gtk.gtk_container_add)(rdr_scroll, rdr_view);
    RawTabViews {
        paned,
        src_scroll,
        rdr_scroll,
        src_view,
        rdr_view,
    }
}

pub(crate) fn build_linux_tab(
    spec: TabInitSpec,
    views: RawTabViews,
    src_wrap: GtkWidget,
    gutter_area: GtkWidget,
    text: &str,
    large: bool,
) -> LinuxTab {
    let watch = watch_and_compare_gtk::TabWatchState::from_path(spec.path.as_deref());
    LinuxTab {
        path: spec.path,
        title: spec.title,
        encoding: spec.encoding,
        line_ending: spec.line_ending,
        format: spec.format,
        dirty: false,
        meta_dirty: false,
        read_only: false,
        reader_hits: Vec::new(),
        reader_headings: Vec::new(),
        revealed_secrets: Vec::new(),
        page_root: views.paned,
        paned: views.paned,
        src_wrap,
        gutter_area,
        src_scroll: views.src_scroll,
        rdr_scroll: views.rdr_scroll,
        src_view: views.src_view,
        rdr_view: views.rdr_view,
        sync_scroll_guard: notezero::core::sync_scroll::SyncScrollGuard::new(),
        ast_cache: IncrementalReaderCache::new(),
        undo: reader_interactive::new_undo_stack(text),
        fold: notezero::core::code_fold::FoldState::default(),
        full_text: if large {
            String::new()
        } else {
            text.to_owned()
        },
        multi_cursor: notezero::core::multi_cursor::MultiCursorState::default(),
        bookmarks: notezero::core::bookmarks::BookmarkSet::default(),
        watch,
        stats: spec.stats,
        reader_rendered: false,
        follow_tail: false,
    }
}

pub(crate) unsafe fn read_file_bytes_or_notice(app: &mut LinuxApp, path: &str) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(b) => Some(b),
        Err(e) => {
            let msg = format!("Failed to open {path}: {e}");
            eprintln!("notezero: {msg}");
            reader_interactive::set_status_notice(app, &msg);
            None
        }
    }
}

pub(crate) unsafe fn pack_and_append_tab_page(
    app: &mut LinuxApp,
    views: &RawTabViews,
    src_wrap: GtkWidget,
    title: &str,
) -> c_int {
    (app.gtk.gtk_paned_pack1)(views.paned, src_wrap, 1, 0);
    (app.gtk.gtk_paned_pack2)(views.paned, views.rdr_scroll, 1, 0);
    let tab_lbl = (app.gtk.gtk_label_new)(cstr(title).as_ptr());
    let page_idx = (app.gtk.gtk_notebook_append_page)(app.notebook, views.paned, tab_lbl);
    (app.gtk.gtk_widget_show_all)(views.paned);
    page_idx
}

pub(crate) unsafe fn finalize_opened_tab(
    app: &mut LinuxApp,
    page_idx: c_int,
    large: bool,
    text_len: usize,
) {
    app.last_find_char_offset = None;
    if large {
        app.mode = large_file_gtk::initial_view_mode(app.mode, text_len);
    }
    (app.gtk.gtk_notebook_set_current_page)(app.notebook, page_idx);
    app.apply_mode_to_all_tabs();
    if page_idx >= 0
        && app
            .tabs
            .get(page_idx as usize)
            .is_some_and(|t| !t.reader_rendered)
    {
        app.refresh_reader_and_status(page_idx as usize);
    }
}

pub(crate) unsafe fn build_window_and_header(
    gtk: &GtkLib,
    window_w: c_int,
    window_h: c_int,
) -> (GtkWidget, GtkWidget) {
    let window = (gtk.gtk_window_new)(GTK_WINDOW_TOPLEVEL);
    (gtk.gtk_window_set_default_size)(window, window_w, window_h);
    (gtk.gtk_window_set_title)(window, cstr("Untitled — NoteZero").as_ptr());
    let header = (gtk.gtk_header_bar_new)();
    (gtk.gtk_header_bar_set_show_close_button)(header, 1);
    (gtk.gtk_header_bar_set_title)(header, cstr("NoteZero").as_ptr());
    (gtk.gtk_window_set_titlebar)(window, header);
    (window, header)
}

pub(crate) unsafe fn connect_header_and_panel_signals(
    app: &LinuxApp,
    app_ptr: GPointer,
    header_btns: [GtkWidget; 7],
    on_switch_page: unsafe extern "C" fn(GPointer, GPointer, u32, GPointer),
) {
    type Cb2 = unsafe extern "C" fn(GPointer, GPointer);
    let cb = |f: Cb2| -> GCallback { std::mem::transmute::<Cb2, GCallback>(f) };
    let [btn_new, btn_close, btn_open, btn_save, btn_find, mode_btn, theme_btn] = header_btns;
    for (w, f) in [
        (btn_new, actions::on_new_tab as Cb2),
        (btn_close, actions::on_close_tab),
        (btn_open, actions::on_open),
        (btn_save, actions::on_save),
        (btn_find, find_bar::on_toggle_find),
        (mode_btn, actions::on_toggle_mode),
        (theme_btn, actions::on_toggle_theme),
    ] {
        app.gtk.connect(w, "clicked", cb(f), app_ptr);
    }
    find_bar::connect_signals(app, app_ptr);
    outline_and_bookmarks_gtk::connect_signals(app, app_ptr);
    app.gtk.connect(
        app.notebook,
        "switch-page",
        std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, u32, GPointer), GCallback>(
            on_switch_page,
        ),
        app_ptr,
    );
}

pub(crate) unsafe extern "C" fn on_ipc_tick(data: GPointer) -> c_int {
    let app = &mut *(data as *mut LinuxApp);
    if let Some(incoming) = app.ipc.as_ref().map(IpcServer::poll_incoming) {
        if !incoming.is_empty() {
            for p in incoming {
                app.open_path(&p);
            }
            (app.gtk.gtk_window_present)(app.window);
        }
    }
    1
}

pub(crate) unsafe extern "C" fn on_benchmark_quit(data: GPointer) -> c_int {
    let app = &*(data as *const LinuxApp);
    (app.gtk.gtk_main_quit)();
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_151_tab_title_from_path_handles_normal_and_missing_names() {
        assert_eq!(tab_title_from_path(None), "Untitled");
        assert_eq!(tab_title_from_path(Some("")), "Untitled");
        assert_eq!(tab_title_from_path(Some("/")), "Untitled");
        assert_eq!(tab_title_from_path(Some("/tmp/notes.md")), "notes.md");
        assert_eq!(tab_title_from_path(Some("README.txt")), "README.txt");
    }

    #[test]
    fn rule_151_classify_open_read_only_covers_nul_fs_ro_onenote_and_clean() {
        let (ro, notice) = classify_open_read_only("a\0b\0c", false, false, false);
        assert!(ro);
        assert!(notice
            .as_deref()
            .is_some_and(|n| n.contains("2 embedded NUL byte(s)")));

        let (ro, notice) = classify_open_read_only("plain", false, true, false);
        assert!(ro);
        assert!(notice
            .as_deref()
            .is_some_and(|n| n.contains("file permissions")));

        let (ro, notice) = classify_open_read_only("# OneNote", true, true, true);
        assert!(ro);
        assert!(notice.is_none());

        let (ro, notice) = classify_open_read_only("a\0b", true, false, true);
        assert!(ro);
        assert!(notice
            .as_deref()
            .is_some_and(|n| n.contains("1 embedded NUL byte(s)")));

        let (ro, notice) = classify_open_read_only("ro", true, false, false);
        assert!(ro);
        assert!(notice.is_none());

        let (ro, notice) = classify_open_read_only("editable", false, false, false);
        assert!(!ro);
        assert!(notice.is_none());
    }
}
