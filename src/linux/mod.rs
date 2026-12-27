//! Native Linux GTK 3 desktop GUI for NoteZero (X11 & Wayland, single-instance, zero crates).
mod actions;
mod agent_tools_gtk;
mod bookmark_ops_gtk;
mod bracket_task_gtk;
mod disk_diff_gtk;
mod edit_ops_gtk;
mod encoding_eol_about_gtk;
mod export_ui;
mod find_bar;
mod find_bar_helpers_gtk;
mod find_in_files_dialog;
mod focus_and_goto_gtk;
mod fold_gutter_gtk;
mod font_accent_gtk;
mod gtk_ffi;
mod gtk_ffi_loader;
mod inline_diff_gtk;
mod json_fmt_gtk;
mod large_file_gtk;
mod macros_gtk;
mod md_live_gtk;
mod multicursor_gtk;
mod outline_and_bookmarks_gtk;
mod palette_gtk;
mod print_cups_gtk;
mod print_gtk;
mod quick_open_gtk;
mod reader_image_gtk;
mod reader_interactive;
mod reader_search_gtk;
mod reader_tags;
mod recent_files_gtk;
mod replace_in_files_gtk;
mod search_badge_gtk;
mod secret_shield_gtk;
mod session_io;
mod settings_io_gtk;
mod single_instance;
mod source_highlight;
mod spellcheck_cli_gtk;
mod spellcheck_gtk;
mod status_inspector_gtk;
mod sync_scroll_gtk;
mod tab_open_gtk;
mod tab_ops_gtk;
mod table_ops_gtk;
mod text_ops_gtk;
mod view_chrome_gtk;
mod watch_and_compare_gtk;
mod window_and_tail_gtk;
mod workflow_ops_gtk;
mod workspace_tree_gtk;
use gtk_ffi::{cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_ORIENTATION_VERTICAL};
use notezero::core::{
    cli::GuiLaunchArgs,
    encoding::{compute_stats, Encoding, LineEnding, TextStats},
    find_in_files::is_tab_unsaved,
    reader::{detect_format, DocFormat},
    reader_cache::IncrementalReaderCache,
    settings::{ReaderMode, ThemeMode},
    undo::UndoStack,
};
use single_instance::{try_forward_to_existing, IpcServer};
use std::ffi::c_int;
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
    pub(crate) follow_tail: bool,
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
        let title = tab_open_gtk::tab_title_from_path(path.as_deref());
        let format = detect_format(
            path.as_deref(),
            large_file_gtk::slice_reader_prefix(text, 8192),
        );
        let views = tab_open_gtk::create_tab_views(&self.gtk, self.word_wrap, text.len());
        let (src_view, rdr_view) = (views.src_view, views.rdr_view);
        self.gtk.set_accessible_name(src_view, "Editor");
        self.gtk.set_accessible_name(rdr_view, "Reader View");
        let self_ptr: GPointer = (self as *mut LinuxApp).cast();
        let (src_wrap, gutter_area) =
            fold_gutter_gtk::build_gutter_widget(self, views.src_scroll, self_ptr);
        let page_idx = tab_open_gtk::pack_and_append_tab_page(self, &views, src_wrap, &title);
        view_chrome_gtk::apply_tab_gutter_visibility(self, gutter_area);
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
        sync_scroll_gtk::connect_tab_sync_scroll(
            self,
            views.src_scroll,
            views.rdr_scroll,
            self_ptr,
        );
        let spec = tab_open_gtk::TabInitSpec::new(path, title, enc, eol, format, stats);
        let tab = tab_open_gtk::build_linux_tab(spec, views, src_wrap, gutter_area, text, large);
        self.tabs.push(tab);
        tab_open_gtk::finalize_opened_tab(self, page_idx, large, text.len());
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
        let Some(bytes) = tab_open_gtk::read_file_bytes_or_notice(self, path) else {
            return;
        };
        let fs_ro = std::fs::metadata(path)
            .map(|m| m.permissions().readonly())
            .unwrap_or(false);
        let (text, encoding, line_ending, stats, base_ro) =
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
        let is_onenote = notezero::core::onenote::is_onenote_extension(Some(path));
        let (is_ro, notice) =
            tab_open_gtk::classify_open_read_only(&text, base_ro, fs_ro, is_onenote);
        self.status_notice = notice;
        if self.tabs.len() == 1
            && self.tabs[0].path.is_none()
            && !is_tab_unsaved(self.tabs[0].dirty, self.tabs[0].meta_dirty, false)
        {
            let src_buf = (self.gtk.gtk_text_view_get_buffer)(self.tabs[0].src_view);
            if (self.gtk.gtk_text_buffer_get_char_count)(src_buf) == 0 {
                large_file_gtk::release_and_remove_tab(self, 0);
            }
        }
        let was_large = large_file_gtk::is_large_file(text.len());
        let p = Some(path.to_owned());
        self.add_tab_with_stats(p, &text, encoding, line_ending, Some(stats));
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
        session_io::choose_file(self, action, title)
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
        let reconciled = fold_gutter_gtk::reconcile_linux_edit(&mut app.tabs[idx], &visible);
        fold_gutter_gtk::sync_reprojected_if_needed(app, idx, &visible, &reconciled);
        app.tabs[idx].stats = compute_stats(&reconciled.full_text);
        reader_interactive::record_undo_snapshot(&mut app.tabs[idx], &reconciled.full_text);
        app.tabs[idx].sync_dirty();
        app.tabs[idx].sync_scroll_guard.reset();
        let path_ref = app.tabs[idx].path.as_deref();
        let active_vis = reconciled
            .reprojected_visible
            .as_deref()
            .unwrap_or(&visible);
        source_highlight::apply_live_syntax(&app.gtk, buf, path_ref, active_vis, app.theme);
        app.status_notice = None;
        session_io::mark_session_dirty(app);
        fold_gutter_gtk::queue_gutter_redraw(app, idx);
        if app.active_index() == Some(idx) {
            app.refresh_reader_and_status(idx);
            if app.find_visible {
                search_badge_gtk::refresh_find_badge_for_tab(app, idx);
            }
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
    reader_search_gtk::clear_reader_find_highlights(app, idx);
    if let Some(tab) = app.tabs.get_mut(idx) {
        tab.sync_scroll_guard.reset();
    }
    status_inspector_gtk::clear_transient_status_notice(app, idx);
    watch_and_compare_gtk::check_tab_external_change(app, idx);
    app.refresh_reader_and_status(idx);
    search_badge_gtk::refresh_find_badge_for_tab(app, idx);
    tab_ops_gtk::schedule_focus_active_tab(app);
}

/// Launches the native Linux GTK 3 desktop GUI (X11 & Wayland).
pub fn run(args: GuiLaunchArgs) -> i32 {
    session_io::set_portable_mode(args.portable);
    if !args.new_window && !args.benchmark_exit && try_forward_to_existing(&args.files) {
        return 0;
    }
    let Some(gtk) = settings_io_gtk::init_gtk_display() else {
        return 1;
    };
    unsafe {
        let loaded_settings = settings_io_gtk::load_startup_settings(args.benchmark_exit);
        let prefs = settings_io_gtk::resolve_launch_prefs(&loaded_settings, args.theme_override);
        let (window, header) =
            tab_open_gtk::build_window_and_header(&gtk, prefs.window_w, prefs.window_h);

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
        let (status_label, css_provider) =
            status_inspector_gtk::build_status_bar_and_css(&gtk, root_box);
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
        app.gtk
            .connect(btn_export, "clicked", cb(export_ui::on_export_pdf), app_ptr);
        tab_open_gtk::connect_header_and_panel_signals(
            &app,
            app_ptr,
            [
                btn_new, btn_close, btn_open, btn_save, btn_find, mode_btn, theme_btn,
            ],
            on_switch_page,
        );
        workspace_tree_gtk::connect_signals(&app, app_ptr);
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
        view_chrome_gtk::apply_chrome_visibility(&app);
        (app.gtk.gtk_widget_set_visible)(app.workspace.container, 0);
        actions::finalize_startup_window(&mut app);
        if app.ipc.is_some() {
            (app.gtk.g_timeout_add)(120, tab_open_gtk::on_ipc_tick, app_ptr);
        }
        watch_and_compare_gtk::start_watch_timer(&mut app, app_ptr);
        if args.benchmark_exit {
            (app.gtk.g_timeout_add)(40, tab_open_gtk::on_benchmark_quit, app_ptr);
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
