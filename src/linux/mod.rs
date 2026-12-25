//! Native Linux GTK 3 desktop GUI for NoteZero (X11 & Wayland, single-instance, zero crates).
mod actions;
mod export_ui;
mod find_bar;
mod find_in_files_dialog;
mod focus_and_goto_gtk;
mod fold_gutter_gtk;
mod gtk_ffi;
mod large_file_gtk;
mod macros_gtk;
mod md_live_gtk;
mod multicursor_gtk;
mod outline_and_bookmarks_gtk;
mod palette_gtk;
mod print_gtk;
mod quick_open_gtk;
mod reader_image_gtk;
mod reader_interactive;
mod reader_tags;
mod recent_files_gtk;
mod replace_in_files_gtk;
mod secret_shield_gtk;
mod session_io;
mod settings_io_gtk;
mod single_instance;
mod source_highlight;
mod spellcheck_gtk;
mod status_inspector_gtk;
mod sync_scroll_gtk;
mod tab_ops_gtk;
mod text_ops_gtk;
mod watch_and_compare_gtk;
mod workspace_tree_gtk;
use gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_ORIENTATION_HORIZONTAL,
    GTK_ORIENTATION_VERTICAL, GTK_STYLE_PROVIDER_PRIORITY_APPLICATION, GTK_WINDOW_TOPLEVEL,
    GTK_WRAP_WORD,
};
use notezero::core::{
    cli::GuiLaunchArgs,
    encoding::{compute_stats, Encoding, LineEnding, TextStats},
    reader::{detect_format, DocFormat},
    reader_cache::IncrementalReaderCache,
    settings::{ReaderMode, ThemeMode},
    undo::UndoStack,
};
use single_instance::{try_forward_to_existing, IpcServer};
use std::ffi::c_int;
use std::path::Path;
struct LinuxTab {
    path: Option<String>,
    title: String,
    encoding: Encoding,
    line_ending: LineEnding,
    format: DocFormat,
    dirty: bool,
    pub(crate) meta_dirty: bool,
    read_only: bool,
    reader_hits: Vec<reader_tags::LinuxReaderHit>,
    reader_headings: Vec<reader_tags::LinuxHeadingAnchor>,
    revealed_secrets: Vec<usize>,
    page_root: GtkWidget,
    paned: GtkWidget,
    src_wrap: GtkWidget,
    gutter_area: GtkWidget,
    pub(crate) src_scroll: GtkWidget,
    rdr_scroll: GtkWidget,
    src_view: GtkWidget,
    rdr_view: GtkWidget,
    pub(crate) sync_scroll_guard: notezero::core::sync_scroll::SyncScrollGuard,
    ast_cache: IncrementalReaderCache,
    pub(crate) undo: UndoStack,
    pub(crate) fold: notezero::core::code_fold::FoldState,
    pub(crate) full_text: String,
    pub(crate) multi_cursor: notezero::core::multi_cursor::MultiCursorState,
    pub(crate) bookmarks: notezero::core::bookmarks::BookmarkSet,
    pub(crate) watch: watch_and_compare_gtk::TabWatchState,
    pub(crate) stats: TextStats,
    pub(crate) reader_rendered: bool,
}
struct LinuxApp {
    gtk: GtkLib,
    window: GtkWidget,
    header: GtkWidget,
    notebook: GtkWidget,
    status_label: GtkWidget,
    find_bar: find_bar::FindBarWidgets,
    mode_btn: GtkWidget,
    theme_btn: GtkWidget,
    css_provider: GPointer,
    mode: ReaderMode,
    pub(crate) user_mode: ReaderMode,
    theme: ThemeMode,
    tabs: Vec<LinuxTab>,
    ipc: Option<IpcServer>,
    find_visible: bool,
    replace_visible: bool,
    benchmark_exit: bool,
    force_encoding: Option<Encoding>,
    last_find_char_offset: Option<usize>,
    zoom_pct: i32,
    word_wrap: bool,
    pub(crate) find_files_state: GPointer,
    pub(crate) palette_state: GPointer,
    pub(crate) outline: outline_and_bookmarks_gtk::OutlineSidebar,
    pub(crate) pending_scroll: Option<(usize, usize, usize)>,
    pub(crate) status_notice: Option<String>,
    pub(crate) recovery: session_io::LinuxRecoveryState,
    pub(crate) gutter_ffi: Option<fold_gutter_gtk::GutterFfi>,
    pub(crate) split_compare: notezero::core::split_compare::SplitCompareSession,
    pub(crate) watch_timer_id: u32,
    pub(crate) pending_focus_source_id: u32,
    pub(crate) pending_notice_clear: std::cell::RefCell<Option<(u32, String)>>,
    pub(crate) macro_recorder: notezero::core::macros::MacroRecorder,
    pub(crate) spellcheck_enabled: bool,
    pub(crate) mask_secrets: bool,
    pub(crate) sync_scroll_enabled: bool,
    pub(crate) settings: notezero::core::settings::Settings,
    pub(crate) theme_overridden: bool,
    pub(crate) workspace: workspace_tree_gtk::WorkspaceSidebar,
    pub(crate) focus: focus_and_goto_gtk::FocusModeState,
    pub(crate) closed_tabs: tab_ops_gtk::ClosedTabHistory,
}
impl LinuxApp {
    unsafe fn apply_theme(&mut self) {
        large_file_gtk::apply_theme_all_tabs(self);
        focus_and_goto_gtk::refresh_all_tabs_focus(self);
    }
    unsafe fn active_index(&self) -> Option<usize> {
        let idx = (self.gtk.gtk_notebook_get_current_page)(self.notebook);
        (idx >= 0 && (idx as usize) < self.tabs.len()).then_some(idx as usize)
    }
    unsafe fn refresh_reader_and_status(&mut self, idx: usize) {
        reader_interactive::refresh_reader_and_status(self, idx);
        watch_and_compare_gtk::render_compare_or_clone_if_active(self, idx);
        outline_and_bookmarks_gtk::refresh_outline(self, idx);
        focus_and_goto_gtk::sync_focus_and_typewriter(self, idx);
        session_io::mark_session_dirty(self);
    }
    unsafe fn apply_mode_to_all_tabs(&mut self) {
        large_file_gtk::apply_mode_all_tabs(self);
    }
    unsafe fn add_tab(&mut self, path: Option<String>, text: &str, enc: Encoding, eol: LineEnding) {
        self.add_tab_with_stats(path, text, enc, eol, None);
    }
    unsafe fn add_tab_with_stats(
        &mut self,
        path: Option<String>,
        text: &str,
        enc: Encoding,
        eol: LineEnding,
        precomputed_stats: Option<TextStats>,
    ) {
        let large = large_file_gtk::is_large_file(text.len());
        let stats = precomputed_stats.unwrap_or_else(|| compute_stats(text));
        let title = path
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_owned();
        let format = detect_format(
            path.as_deref(),
            large_file_gtk::slice_reader_prefix(text, 8192),
        );
        let paned = (self.gtk.gtk_paned_new)(GTK_ORIENTATION_HORIZONTAL);
        let null = std::ptr::null_mut();
        let src_scroll = (self.gtk.gtk_scrolled_window_new)(null, null);
        let rdr_scroll = (self.gtk.gtk_scrolled_window_new)(null, null);
        let src_view = (self.gtk.gtk_text_view_new)();
        self.gtk.set_accessible_name(src_view, "Editor");
        large_file_gtk::configure_source_view(&self.gtk, src_view, self.word_wrap, text.len());
        (self.gtk.gtk_container_add)(src_scroll, src_view);
        let rdr_view = (self.gtk.gtk_text_view_new)();
        self.gtk.set_accessible_name(rdr_view, "Reader View");
        (self.gtk.gtk_text_view_set_editable)(rdr_view, 0);
        (self.gtk.gtk_text_view_set_wrap_mode)(rdr_view, GTK_WRAP_WORD);
        reader_interactive::configure_reader_view(&self.gtk, rdr_view);
        (self.gtk.gtk_container_add)(rdr_scroll, rdr_view);
        let self_ptr: GPointer = (self as *mut LinuxApp).cast();
        let (src_wrap, gutter_area) =
            fold_gutter_gtk::build_gutter_widget(self, src_scroll, self_ptr);
        (self.gtk.gtk_paned_pack1)(paned, src_wrap, 1, 0);
        (self.gtk.gtk_paned_pack2)(paned, rdr_scroll, 1, 0);
        let tab_lbl = (self.gtk.gtk_label_new)(cstr(&title).as_ptr());
        let page_idx = (self.gtk.gtk_notebook_append_page)(self.notebook, paned, tab_lbl);
        (self.gtk.gtk_widget_show_all)(paned);
        let src_buf = (self.gtk.gtk_text_view_get_buffer)(src_view);
        {
            let _suppress = gtk_ffi::SuppressChangeGuard::enter();
            self.gtk.write_buffer(src_buf, text);
            if !large {
                let p = path.as_deref();
                source_highlight::apply_live_syntax(&self.gtk, src_buf, p, text, self.theme);
            }
        }
        self.gtk.connect(
            src_buf,
            "changed",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
                on_buffer_changed,
            ),
            self_ptr,
        );
        source_highlight::connect_editor_assist(&self.gtk, src_view, src_buf, self_ptr);
        reader_interactive::connect_reader_clicks(&self.gtk, rdr_view, self_ptr);
        sync_scroll_gtk::connect_tab_sync_scroll(self, src_scroll, rdr_scroll, self_ptr);
        let watch = watch_and_compare_gtk::TabWatchState::from_path(path.as_deref());
        self.tabs.push(LinuxTab {
            path,
            title,
            encoding: enc,
            line_ending: eol,
            format,
            dirty: false,
            meta_dirty: false,
            read_only: false,
            reader_hits: Vec::new(),
            reader_headings: Vec::new(),
            revealed_secrets: Vec::new(),
            page_root: paned,
            paned,
            src_wrap,
            gutter_area,
            src_scroll,
            rdr_scroll,
            src_view,
            rdr_view,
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
            stats,
            reader_rendered: false,
        });
        self.last_find_char_offset = None;
        if large {
            self.mode = large_file_gtk::initial_view_mode(self.mode, text.len());
        }
        (self.gtk.gtk_notebook_set_current_page)(self.notebook, page_idx);
        self.apply_mode_to_all_tabs();
        if page_idx >= 0 && !self.tabs[page_idx as usize].reader_rendered {
            self.refresh_reader_and_status(page_idx as usize);
        }
    }
    pub(crate) unsafe fn open_path(&mut self, path: &str) {
        let tab_paths: Vec<Option<&str>> = self.tabs.iter().map(|t| t.path.as_deref()).collect();
        if let Some(existing_idx) = reader_interactive::find_open_tab_index(&tab_paths, path) {
            (self.gtk.gtk_notebook_set_current_page)(self.notebook, existing_idx as c_int);
            self.refresh_reader_and_status(existing_idx);
            tab_ops_gtk::focus_tab_pane(self, existing_idx);
            recent_files_gtk::record_recent_file(self, path);
            return;
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                let msg = format!("Failed to open {path}: {e}");
                eprintln!("notezero: {msg}");
                reader_interactive::set_status_notice(self, &msg);
                return;
            }
        };
        let fs_ro = std::fs::metadata(path)
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);
        let (text, encoding, line_ending, stats, mut is_ro) =
            match notezero::core::onenote::try_extract_onenote(Some(path), &bytes) {
                Some(Ok(md)) => {
                    drop(bytes);
                    let st = compute_stats(&md);
                    (md, Encoding::Utf8, LineEnding::Lf, st, true)
                }
                Some(Err(err)) => {
                    let msg = format!("Failed to open OneNote ({path}): {err}");
                    eprintln!("notezero: {msg}");
                    reader_interactive::set_status_notice(self, &msg);
                    return;
                }
                None => {
                    let (t, enc, eol, st) =
                        large_file_gtk::fast_decode_owned(bytes, self.force_encoding);
                    (t, enc, eol, st, fs_ro)
                }
            };
        let nul_count = text.as_bytes().iter().filter(|&&b| b == 0).count();
        if nul_count > 0 {
            is_ro = true;
            self.status_notice = Some(format!(
                "Opened read-only: replaced {nul_count} embedded NUL byte(s) — Save As to write copy."
            ));
        } else if fs_ro && !notezero::core::onenote::is_onenote_extension(Some(path)) {
            self.status_notice =
                Some("Opened read-only (file permissions) — Save As to write copy.".to_owned());
        } else {
            self.status_notice = None;
        }
        if self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].dirty {
            let src_buf = (self.gtk.gtk_text_view_get_buffer)(self.tabs[0].src_view);
            if (self.gtk.gtk_text_buffer_get_char_count)(src_buf) == 0 {
                large_file_gtk::release_and_remove_tab(self, 0);
            }
        }
        let was_large = large_file_gtk::is_large_file(text.len());
        self.add_tab_with_stats(
            Some(path.to_owned()),
            &text,
            encoding,
            line_ending,
            Some(stats),
        );
        drop(text);
        if was_large {
            large_file_gtk::release_heap_to_os();
        }
        if is_ro {
            reader_interactive::mark_last_tab_read_only(self);
        }
        recent_files_gtk::record_recent_file(self, path);
    }
    unsafe fn save_active(&mut self, save_as: bool) {
        if reader_interactive::save_active_tab(self, save_as) {
            watch_and_compare_gtk::sync_active_watch_stamp(self);
            recent_files_gtk::record_active_tab_recent(self);
        }
    }
    unsafe fn choose_file(&self, action: c_int, title: &str) -> Option<String> {
        actions::choose_file(self, action, title)
    }
}
unsafe extern "C" fn on_destroy(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    session_io::cancel_recovery_timer(app);
    watch_and_compare_gtk::cancel_watch_timer(app);
    (app.gtk.gtk_main_quit)();
}
unsafe extern "C" fn on_buffer_changed(buf: GPointer, data: GPointer) {
    if gtk_ffi::is_change_suppressed() {
        return;
    }
    let app = &mut *(data as *mut LinuxApp);
    let target_idx = app
        .tabs
        .iter()
        .position(|t| (app.gtk.gtk_text_view_get_buffer)(t.src_view) == buf)
        .or_else(|| app.active_index());
    if let Some(idx) = target_idx {
        if large_file_gtk::try_handle_large_buffer_change(app, idx, buf) {
            return;
        }
        let visible = app.gtk.read_buffer(buf);
        let full = fold_gutter_gtk::reconcile_linux_edit(&mut app.tabs[idx], &visible);
        app.tabs[idx].stats = compute_stats(&full);
        reader_interactive::record_undo_snapshot(&mut app.tabs[idx], &full);
        app.tabs[idx].dirty = !app.tabs[idx].undo.is_at_saved() || app.tabs[idx].meta_dirty;
        app.tabs[idx].sync_scroll_guard.reset();
        let path_ref = app.tabs[idx].path.as_deref();
        source_highlight::apply_live_syntax(&app.gtk, buf, path_ref, &visible, app.theme);
        app.status_notice = None;
        session_io::mark_session_dirty(app);
        fold_gutter_gtk::queue_gutter_redraw(app, idx);
        if app.active_index() == Some(idx) {
            app.refresh_reader_and_status(idx);
        }
    }
}

unsafe extern "C" fn on_switch_page(_nb: GPointer, _page: GPointer, page_num: u32, data: GPointer) {
    if gtk_ffi::is_change_suppressed() {
        return;
    }
    let app = &mut *(data as *mut LinuxApp);
    app.last_find_char_offset = None;
    let idx = page_num as usize;
    if let Some(tab) = app.tabs.get_mut(idx) {
        tab.sync_scroll_guard.reset();
    }
    status_inspector_gtk::clear_transient_status_notice(app, idx);
    watch_and_compare_gtk::check_tab_external_change(app, idx);
    app.refresh_reader_and_status(idx);
    tab_ops_gtk::schedule_focus_active_tab(app);
}

unsafe extern "C" fn on_ipc_tick(data: GPointer) -> c_int {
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

unsafe extern "C" fn on_benchmark_quit(data: GPointer) -> c_int {
    let app = &*(data as *const LinuxApp);
    (app.gtk.gtk_main_quit)();
    0
}

/// Launches the native Linux GTK 3 desktop GUI (X11 & Wayland).
pub fn run(args: GuiLaunchArgs) -> i32 {
    session_io::set_portable_mode(args.portable);
    if !args.new_window && !args.benchmark_exit && try_forward_to_existing(&args.files) {
        return 0;
    }
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
    if !has_display {
        eprintln!("NoteZero: no DISPLAY or WAYLAND_DISPLAY set (use --export-html or --help in headless mode)");
        return 1;
    }
    let gtk = match GtkLib::load() {
        Ok(g) => g,
        Err(err) => {
            eprintln!("NoteZero Linux GUI error: {err}");
            return 1;
        }
    };
    unsafe {
        let mut argc: c_int = 0;
        let mut argv: *mut *mut std::ffi::c_char = std::ptr::null_mut();
        if (gtk.gtk_init_check)(&mut argc, &mut argv) == 0 {
            eprintln!("NoteZero: failed to initialize GTK display");
            return 1;
        }
        let loaded_settings = settings_io_gtk::load_startup_settings(args.benchmark_exit);
        let prefs = settings_io_gtk::resolve_launch_prefs(&loaded_settings, args.theme_override);
        let window = (gtk.gtk_window_new)(GTK_WINDOW_TOPLEVEL);
        (gtk.gtk_window_set_default_size)(window, prefs.window_w, prefs.window_h);
        (gtk.gtk_window_set_title)(window, cstr("Untitled — NoteZero").as_ptr());
        let header = (gtk.gtk_header_bar_new)();
        (gtk.gtk_header_bar_set_show_close_button)(header, 1);
        (gtk.gtk_header_bar_set_title)(header, cstr("NoteZero").as_ptr());
        (gtk.gtk_window_set_titlebar)(window, header);

        let [btn_new, btn_close, btn_open, btn_save, btn_find] = ["+", "×", "Open", "Save", "Find"]
            .map(|l| (gtk.gtk_button_new_with_label)(cstr(l).as_ptr()));
        (gtk.gtk_widget_set_tooltip_text)(btn_new, cstr("New Tab (Ctrl+N)").as_ptr());
        gtk.set_accessible_name(btn_new, "New Tab");
        (gtk.gtk_widget_set_tooltip_text)(btn_close, cstr("Close Tab (Ctrl+W)").as_ptr());
        gtk.set_accessible_name(btn_close, "Close Tab");
        for w in [btn_new, btn_close, btn_open, btn_save, btn_find] {
            (gtk.gtk_header_bar_pack_start)(header, w);
        }
        let btn_export = export_ui::build_export_pdf_button(&gtk, header);
        let [theme_btn, mode_btn] =
            ["Light", "View: Split"].map(|l| (gtk.gtk_button_new_with_label)(cstr(l).as_ptr()));
        (gtk.gtk_header_bar_pack_end)(header, theme_btn);
        (gtk.gtk_header_bar_pack_end)(header, mode_btn);
        let root_box = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 0);
        (gtk.gtk_container_add)(window, root_box);
        let fb = find_bar::build_find_bar(&gtk, root_box);
        let notebook = (gtk.gtk_notebook_new)();
        (gtk.gtk_notebook_set_scrollable)(notebook, 1);
        let (workspace, ws_paned) =
            workspace_tree_gtk::build_workspace_sidebar(&gtk, header, notebook);
        let outline =
            outline_and_bookmarks_gtk::build_outline_sidebar(&gtk, header, root_box, ws_paned);
        let status_label = (gtk.gtk_label_new)(cstr("Ready").as_ptr());
        (gtk.gtk_label_set_xalign)(status_label, 0.0);
        (gtk.gtk_widget_set_size_request)(status_label, -1, 26);
        (gtk.gtk_box_pack_end)(root_box, status_label, 0, 0, 6);
        let css_provider = (gtk.gtk_css_provider_new)();
        let screen = (gtk.gdk_screen_get_default)();
        if !screen.is_null() {
            (gtk.gtk_style_context_add_provider_for_screen)(
                screen,
                css_provider,
                GTK_STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        let ipc = (!args.new_window && !args.benchmark_exit)
            .then(IpcServer::bind)
            .flatten();
        let mut app = Box::new(LinuxApp {
            gtk,
            window,
            header,
            notebook,
            status_label,
            find_bar: fb,
            mode_btn,
            theme_btn,
            css_provider,
            mode: prefs.mode,
            user_mode: prefs.mode,
            theme: prefs.theme,
            tabs: Vec::new(),
            ipc,
            find_visible: false,
            replace_visible: false,
            benchmark_exit: args.benchmark_exit,
            force_encoding: args.force_encoding,
            last_find_char_offset: None,
            zoom_pct: prefs.zoom_pct,
            word_wrap: prefs.word_wrap,
            find_files_state: std::ptr::null_mut(),
            palette_state: std::ptr::null_mut(),
            outline,
            pending_scroll: None,
            status_notice: None,
            recovery: session_io::LinuxRecoveryState::new(),
            gutter_ffi: fold_gutter_gtk::GutterFfi::load(),
            split_compare: notezero::core::split_compare::SplitCompareSession::default(),
            watch_timer_id: 0,
            pending_focus_source_id: 0,
            pending_notice_clear: std::cell::RefCell::new(None),
            macro_recorder: notezero::core::macros::MacroRecorder::default(),
            spellcheck_enabled: prefs.spellcheck_enabled,
            mask_secrets: prefs.mask_secrets,
            sync_scroll_enabled: prefs.sync_scroll,
            settings: loaded_settings,
            theme_overridden: prefs.theme_overridden,
            workspace,
            focus: focus_and_goto_gtk::FocusModeState::default(),
            closed_tabs: tab_ops_gtk::ClosedTabHistory::default(),
        });
        let app_ptr: GPointer = (&mut *app as *mut LinuxApp).cast();
        app.apply_theme();
        type Cb2 = unsafe extern "C" fn(GPointer, GPointer);
        type Cb3 = unsafe extern "C" fn(GPointer, GPointer, GPointer) -> c_int;
        let cb = |f: Cb2| -> GCallback { std::mem::transmute::<Cb2, GCallback>(f) };
        let cb3 = |f: Cb3| -> GCallback { std::mem::transmute::<Cb3, GCallback>(f) };
        app.gtk.connect(window, "destroy", cb(on_destroy), app_ptr);
        for (sig, f) in [
            ("delete-event", actions::on_delete_event as Cb3),
            ("key-press-event", actions::on_key_press as Cb3),
        ] {
            app.gtk.connect(window, sig, cb3(f), app_ptr);
        }
        for (w, f) in [
            (btn_new, actions::on_new_tab as Cb2),
            (btn_close, actions::on_close_tab),
            (btn_open, actions::on_open),
            (btn_save, actions::on_save),
            (btn_find, find_bar::on_toggle_find),
            (btn_export, export_ui::on_export_pdf),
            (mode_btn, actions::on_toggle_mode),
            (theme_btn, actions::on_toggle_theme),
        ] {
            app.gtk.connect(w, "clicked", cb(f), app_ptr);
        }
        find_bar::connect_signals(&app, app_ptr);
        outline_and_bookmarks_gtk::connect_signals(&app, app_ptr);
        workspace_tree_gtk::connect_signals(&app, app_ptr);
        app.gtk.connect(
            notebook,
            "switch-page",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, u32, GPointer), GCallback>(
                on_switch_page,
            ),
            app_ptr,
        );
        if args.files.is_empty() {
            if !session_io::restore_session_tabs(&mut app) {
                app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
                session_io::cancel_recovery_timer(&mut app);
            }
        } else {
            for f in &args.files {
                app.open_path(f);
            }
            if app.tabs.is_empty() {
                app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
            }
        }
        (app.gtk.gtk_widget_show_all)(window);
        (app.gtk.gtk_widget_set_visible)(app.workspace.container, 0);
        actions::finalize_startup_window(&mut app);
        if app.ipc.is_some() {
            (app.gtk.g_timeout_add)(120, on_ipc_tick, app_ptr);
        }
        watch_and_compare_gtk::start_watch_timer(&mut app, app_ptr);
        if args.benchmark_exit {
            (app.gtk.g_timeout_add)(40, on_benchmark_quit, app_ptr);
        }
        (app.gtk.gtk_main)();
        settings_io_gtk::persist_settings(&mut app);
        workspace_tree_gtk::close_quick_open_if_open(&mut app);
        session_io::cancel_recovery_timer(&mut app);
        watch_and_compare_gtk::cancel_watch_timer(&mut app);
        tab_ops_gtk::cancel_pending_tab_focus(&mut app);
        status_inspector_gtk::cancel_pending_notice_clear(&mut app);
        drop(app);
    }
    0
}
