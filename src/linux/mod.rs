//! Native Linux GTK 3 desktop GUI for NoteZero (X11 & Wayland, single-instance, zero crates).

mod gtk_ffi;
mod single_instance;

use std::ffi::{c_int, CStr};
use std::path::Path;

use notezero::core::cli::GuiLaunchArgs;
use notezero::core::design_tokens::SemanticPalette;
use notezero::core::encoding::{compute_stats, decode_bytes, encode_bytes, Encoding, LineEnding};
use notezero::core::reader::{detect_format, document_plain_text, DocFormat};
use notezero::core::reader_cache::IncrementalReaderCache;
use notezero::core::settings::{ReaderMode, ThemeMode};

use gtk_ffi::{
    cstr, GCallback, GPointer, GtkLib, GtkWidget, GTK_FILE_CHOOSER_ACTION_OPEN,
    GTK_FILE_CHOOSER_ACTION_SAVE, GTK_ORIENTATION_HORIZONTAL, GTK_ORIENTATION_VERTICAL,
    GTK_RESPONSE_ACCEPT, GTK_RESPONSE_CANCEL, GTK_STYLE_PROVIDER_PRIORITY_APPLICATION,
    GTK_WINDOW_TOPLEVEL, GTK_WRAP_WORD,
};
use single_instance::{try_forward_to_existing, IpcServer};

struct LinuxTab {
    path: Option<String>,
    title: String,
    encoding: Encoding,
    line_ending: LineEnding,
    format: DocFormat,
    dirty: bool,
    page_root: GtkWidget,
    paned: GtkWidget,
    src_scroll: GtkWidget,
    rdr_scroll: GtkWidget,
    src_view: GtkWidget,
    rdr_view: GtkWidget,
    ast_cache: IncrementalReaderCache,
}

struct LinuxApp {
    gtk: GtkLib,
    window: GtkWidget,
    header: GtkWidget,
    notebook: GtkWidget,
    status_label: GtkWidget,
    find_box: GtkWidget,
    find_entry: GtkWidget,
    mode_btn: GtkWidget,
    theme_btn: GtkWidget,
    css_provider: GPointer,
    mode: ReaderMode,
    theme: ThemeMode,
    tabs: Vec<LinuxTab>,
    ipc: Option<IpcServer>,
    suppress_change: bool,
    find_visible: bool,
}

fn build_css(theme: ThemeMode) -> String {
    let p = match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    };
    format!(
        "window, box, notebook, headerbar {{ background-color: {mica}; color: {fg}; }}\n\
         textview, textview text {{ background-color: {canvas}; color: {fg}; font-size: 14px; }}\n\
         headerbar button, box button {{ background: {surface}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 10px; }}\n\
         headerbar button:hover, box button:hover {{ background: {hover}; }}\n\
         notebook header {{ background-color: {mica}; border-bottom: 1px solid {border}; }}\n\
         notebook tab {{ padding: 6px 12px; color: {muted}; }}\n\
         notebook tab:checked {{ background-color: {canvas}; color: {fg}; border-bottom: 2px solid {accent}; }}\n\
         entry {{ background-color: {canvas}; color: {fg}; border: 1px solid {border}; border-radius: 6px; padding: 4px 8px; }}\n",
        mica = p.mica_base.to_css_hex(),
        canvas = p.canvas_bg.to_css_hex(),
        surface = p.pane_bg.to_css_hex(),
        hover = p.hover_bg.to_css_hex(),
        border = p.control_stroke.to_css_hex(),
        fg = p.text_primary.to_css_hex(),
        muted = p.text_secondary.to_css_hex(),
        accent = p.accent.to_css_hex(),
    )
}

impl LinuxApp {
    unsafe fn apply_theme(&mut self) {
        let css = build_css(self.theme);
        (self.gtk.gtk_css_provider_load_from_data)(
            self.css_provider,
            css.as_ptr().cast(),
            css.len() as isize,
            std::ptr::null_mut(),
        );
        let lbl = match self.theme {
            ThemeMode::Dark => cstr("Light"),
            _ => cstr("Dark"),
        };
        (self.gtk.gtk_button_set_label)(self.theme_btn, lbl.as_ptr());
    }

    unsafe fn active_index(&self) -> Option<usize> {
        let idx = (self.gtk.gtk_notebook_get_current_page)(self.notebook);
        if idx >= 0 && (idx as usize) < self.tabs.len() {
            Some(idx as usize)
        } else {
            None
        }
    }

    unsafe fn refresh_reader_and_status(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        let src_buf = (self.gtk.gtk_text_view_get_buffer)(tab.src_view);
        let text = self.gtk.read_buffer(src_buf);
        tab.format = detect_format(tab.path.as_deref(), &text);
        let doc = tab.ast_cache.parse_document(&text, tab.path.as_deref());
        let rendered = document_plain_text(&doc);
        let rdr_buf = (self.gtk.gtk_text_view_get_buffer)(tab.rdr_view);
        self.gtk.write_buffer(rdr_buf, &rendered);

        let stats = compute_stats(&text);
        let prefix = if tab.dirty { "*" } else { "" };
        let tab_lbl = cstr(&format!("{prefix}{}", tab.title));
        (self.gtk.gtk_notebook_set_tab_label_text)(self.notebook, tab.page_root, tab_lbl.as_ptr());

        let win_title = cstr(&format!("{prefix}{} — NoteZero", tab.title));
        (self.gtk.gtk_window_set_title)(self.window, win_title.as_ptr());
        (self.gtk.gtk_header_bar_set_title)(self.header, win_title.as_ptr());
        let sub = cstr(tab.path.as_deref().unwrap_or("Unsaved buffer"));
        (self.gtk.gtk_header_bar_set_subtitle)(self.header, sub.as_ptr());

        let status = cstr(&format!(
            "{} lines  |  {} words  |  {} chars  |  {} min read  |  {}  |  {}  |  {}",
            stats.lines,
            stats.words,
            stats.chars,
            stats.reading_minutes,
            tab.format.badge(),
            tab.line_ending.short_name(),
            tab.encoding.display_name(),
        ));
        (self.gtk.gtk_label_set_text)(self.status_label, status.as_ptr());
    }

    unsafe fn apply_mode_to_all_tabs(&mut self) {
        let mode_lbl = match self.mode {
            ReaderMode::Reader => "View: Reader",
            ReaderMode::Split => "View: Split",
            ReaderMode::Source => "View: Source",
        };
        let ml = cstr(mode_lbl);
        (self.gtk.gtk_button_set_label)(self.mode_btn, ml.as_ptr());
        for tab in &self.tabs {
            match self.mode {
                ReaderMode::Source => {
                    (self.gtk.gtk_widget_set_visible)(tab.src_scroll, 1);
                    (self.gtk.gtk_widget_set_visible)(tab.rdr_scroll, 0);
                }
                ReaderMode::Reader => {
                    (self.gtk.gtk_widget_set_visible)(tab.src_scroll, 0);
                    (self.gtk.gtk_widget_set_visible)(tab.rdr_scroll, 1);
                }
                ReaderMode::Split => {
                    (self.gtk.gtk_widget_set_visible)(tab.src_scroll, 1);
                    (self.gtk.gtk_widget_set_visible)(tab.rdr_scroll, 1);
                    (self.gtk.gtk_paned_set_position)(tab.paned, 540);
                }
            }
        }
    }

    unsafe fn add_tab(&mut self, path: Option<String>, text: &str, enc: Encoding, eol: LineEnding) {
        let title = path
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_owned();
        let format = detect_format(path.as_deref(), text);

        let paned = (self.gtk.gtk_paned_new)(GTK_ORIENTATION_HORIZONTAL);
        let src_scroll =
            (self.gtk.gtk_scrolled_window_new)(std::ptr::null_mut(), std::ptr::null_mut());
        let rdr_scroll =
            (self.gtk.gtk_scrolled_window_new)(std::ptr::null_mut(), std::ptr::null_mut());

        let src_view = (self.gtk.gtk_text_view_new)();
        (self.gtk.gtk_text_view_set_monospace)(src_view, 1);
        (self.gtk.gtk_text_view_set_wrap_mode)(src_view, GTK_WRAP_WORD);
        (self.gtk.gtk_text_view_set_left_margin)(src_view, 16);
        (self.gtk.gtk_text_view_set_right_margin)(src_view, 16);
        (self.gtk.gtk_text_view_set_top_margin)(src_view, 12);
        (self.gtk.gtk_text_view_set_bottom_margin)(src_view, 12);
        (self.gtk.gtk_container_add)(src_scroll, src_view);

        let rdr_view = (self.gtk.gtk_text_view_new)();
        (self.gtk.gtk_text_view_set_editable)(rdr_view, 0);
        (self.gtk.gtk_text_view_set_wrap_mode)(rdr_view, GTK_WRAP_WORD);
        (self.gtk.gtk_text_view_set_left_margin)(rdr_view, 28);
        (self.gtk.gtk_text_view_set_right_margin)(rdr_view, 28);
        (self.gtk.gtk_text_view_set_top_margin)(rdr_view, 16);
        (self.gtk.gtk_text_view_set_bottom_margin)(rdr_view, 16);
        (self.gtk.gtk_container_add)(rdr_scroll, rdr_view);

        (self.gtk.gtk_paned_pack1)(paned, src_scroll, 1, 0);
        (self.gtk.gtk_paned_pack2)(paned, rdr_scroll, 1, 0);

        let tab_lbl = (self.gtk.gtk_label_new)(cstr(&title).as_ptr());
        let page_idx = (self.gtk.gtk_notebook_append_page)(self.notebook, paned, tab_lbl);
        (self.gtk.gtk_widget_show_all)(paned);

        self.suppress_change = true;
        let src_buf = (self.gtk.gtk_text_view_get_buffer)(src_view);
        self.gtk.write_buffer(src_buf, text);
        self.suppress_change = false;

        let self_ptr: GPointer = (self as *mut LinuxApp).cast();
        self.gtk.connect(
            src_buf,
            "changed",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(
                on_buffer_changed,
            ),
            self_ptr,
        );

        self.tabs.push(LinuxTab {
            path,
            title,
            encoding: enc,
            line_ending: eol,
            format,
            dirty: false,
            page_root: paned,
            paned,
            src_scroll,
            rdr_scroll,
            src_view,
            rdr_view,
            ast_cache: IncrementalReaderCache::new(),
        });
        (self.gtk.gtk_notebook_set_current_page)(self.notebook, page_idx);
        self.apply_mode_to_all_tabs();
        if page_idx >= 0 {
            self.refresh_reader_and_status(page_idx as usize);
        }
    }

    unsafe fn open_path(&mut self, path: &str) {
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let dec = decode_bytes(&bytes);
        if self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].dirty {
            let src_buf = (self.gtk.gtk_text_view_get_buffer)(self.tabs[0].src_view);
            if self.gtk.read_buffer(src_buf).is_empty() {
                (self.gtk.gtk_notebook_remove_page)(self.notebook, 0);
                self.tabs.remove(0);
            }
        }
        self.add_tab(
            Some(path.to_owned()),
            &dec.text,
            dec.encoding,
            dec.line_ending,
        );
    }

    unsafe fn save_active(&mut self, save_as: bool) {
        let Some(idx) = self.active_index() else {
            return;
        };
        let target_path = if !save_as {
            self.tabs[idx].path.clone()
        } else {
            None
        }
        .or_else(|| self.choose_file(GTK_FILE_CHOOSER_ACTION_SAVE, "Save File"));
        let Some(path) = target_path else {
            return;
        };
        let src_buf = (self.gtk.gtk_text_view_get_buffer)(self.tabs[idx].src_view);
        let text = self.gtk.read_buffer(src_buf);
        let (bytes, _) = encode_bytes(&text, self.tabs[idx].encoding, self.tabs[idx].line_ending);
        if std::fs::write(&path, bytes).is_ok() {
            let title = Path::new(&path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&path)
                .to_owned();
            self.tabs[idx].path = Some(path);
            self.tabs[idx].title = title;
            self.tabs[idx].dirty = false;
            self.refresh_reader_and_status(idx);
        }
    }

    unsafe fn choose_file(&self, action: c_int, title: &str) -> Option<String> {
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

unsafe extern "C" fn on_destroy(_w: GPointer, data: GPointer) {
    let app = &*(data as *const LinuxApp);
    (app.gtk.gtk_main_quit)();
}

unsafe extern "C" fn on_new_tab(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
}

unsafe extern "C" fn on_open(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    if let Some(p) = app.choose_file(GTK_FILE_CHOOSER_ACTION_OPEN, "Open File") {
        app.open_path(&p);
    }
}

unsafe extern "C" fn on_save(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.save_active(false);
}

unsafe extern "C" fn on_toggle_mode(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.mode = match app.mode {
        ReaderMode::Split => ReaderMode::Source,
        ReaderMode::Source => ReaderMode::Reader,
        ReaderMode::Reader => ReaderMode::Split,
    };
    app.apply_mode_to_all_tabs();
}

unsafe extern "C" fn on_toggle_theme(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.theme = match app.theme {
        ThemeMode::Dark => ThemeMode::Light,
        _ => ThemeMode::Dark,
    };
    app.apply_theme();
}

unsafe extern "C" fn on_toggle_find(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.find_visible = !app.find_visible;
    (app.gtk.gtk_widget_set_visible)(app.find_box, i32::from(app.find_visible));
}

unsafe extern "C" fn on_find_activate(_w: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    let raw = (app.gtk.gtk_entry_get_text)(app.find_entry);
    if raw.is_null() {
        return;
    }
    let query = CStr::from_ptr(raw).to_string_lossy();
    let Some(idx) = app.active_index() else {
        return;
    };
    let src_buf = (app.gtk.gtk_text_view_get_buffer)(app.tabs[idx].src_view);
    let text = app.gtk.read_buffer(src_buf);
    let count = if query.is_empty() {
        0
    } else {
        text.matches(query.as_ref()).count()
    };
    let msg = cstr(&format!("Find '{query}': {count} match(es)"));
    (app.gtk.gtk_label_set_text)(app.status_label, msg.as_ptr());
}

unsafe extern "C" fn on_buffer_changed(_buf: GPointer, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    if app.suppress_change {
        return;
    }
    if let Some(idx) = app.active_index() {
        app.tabs[idx].dirty = true;
        app.refresh_reader_and_status(idx);
    }
}

unsafe extern "C" fn on_switch_page(_nb: GPointer, _page: GPointer, page_num: u32, data: GPointer) {
    let app = &mut *(data as *mut LinuxApp);
    app.refresh_reader_and_status(page_num as usize);
}

unsafe extern "C" fn on_ipc_tick(data: GPointer) -> c_int {
    let app = &mut *(data as *mut LinuxApp);
    let incoming = app
        .ipc
        .as_ref()
        .map(IpcServer::poll_incoming)
        .unwrap_or_default();
    if !incoming.is_empty() {
        for p in incoming {
            app.open_path(&p);
        }
        (app.gtk.gtk_window_present)(app.window);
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

        let window = (gtk.gtk_window_new)(GTK_WINDOW_TOPLEVEL);
        (gtk.gtk_window_set_default_size)(window, 1120, 740);
        (gtk.gtk_window_set_title)(window, cstr("Untitled — NoteZero").as_ptr());

        let header = (gtk.gtk_header_bar_new)();
        (gtk.gtk_header_bar_set_show_close_button)(header, 1);
        (gtk.gtk_header_bar_set_title)(header, cstr("NoteZero").as_ptr());
        (gtk.gtk_window_set_titlebar)(window, header);

        let btn_new = (gtk.gtk_button_new_with_label)(cstr("+").as_ptr());
        (gtk.gtk_widget_set_tooltip_text)(btn_new, cstr("New Tab").as_ptr());
        let btn_open = (gtk.gtk_button_new_with_label)(cstr("Open").as_ptr());
        let btn_save = (gtk.gtk_button_new_with_label)(cstr("Save").as_ptr());
        let btn_find = (gtk.gtk_button_new_with_label)(cstr("Find").as_ptr());
        (gtk.gtk_header_bar_pack_start)(header, btn_new);
        (gtk.gtk_header_bar_pack_start)(header, btn_open);
        (gtk.gtk_header_bar_pack_start)(header, btn_save);
        (gtk.gtk_header_bar_pack_start)(header, btn_find);

        let theme_btn = (gtk.gtk_button_new_with_label)(cstr("Light").as_ptr());
        let mode_btn = (gtk.gtk_button_new_with_label)(cstr("View: Split").as_ptr());
        (gtk.gtk_header_bar_pack_end)(header, theme_btn);
        (gtk.gtk_header_bar_pack_end)(header, mode_btn);

        let root_box = (gtk.gtk_box_new)(GTK_ORIENTATION_VERTICAL, 0);
        (gtk.gtk_container_add)(window, root_box);

        let find_box = (gtk.gtk_box_new)(GTK_ORIENTATION_HORIZONTAL, 6);
        let find_entry = (gtk.gtk_entry_new)();
        (gtk.gtk_entry_set_placeholder_text)(
            find_entry,
            cstr("Find in document (Enter)…").as_ptr(),
        );
        (gtk.gtk_box_pack_start)(find_box, find_entry, 1, 1, 8);
        (gtk.gtk_box_pack_start)(root_box, find_box, 0, 0, 4);

        let notebook = (gtk.gtk_notebook_new)();
        (gtk.gtk_notebook_set_scrollable)(notebook, 1);
        (gtk.gtk_box_pack_start)(root_box, notebook, 1, 1, 0);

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

        let ipc = if !args.new_window && !args.benchmark_exit {
            IpcServer::bind()
        } else {
            None
        };
        let mut app = Box::new(LinuxApp {
            gtk,
            window,
            header,
            notebook,
            status_label,
            find_box,
            find_entry,
            mode_btn,
            theme_btn,
            css_provider,
            mode: ReaderMode::Split,
            theme: args.theme_override.unwrap_or(ThemeMode::Dark),
            tabs: Vec::new(),
            ipc,
            suppress_change: false,
            find_visible: false,
        });
        let app_ptr: GPointer = (&mut *app as *mut LinuxApp).cast();

        app.apply_theme();
        let cb = |f: unsafe extern "C" fn(GPointer, GPointer)| -> GCallback {
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer), GCallback>(f)
        };
        app.gtk.connect(window, "destroy", cb(on_destroy), app_ptr);
        app.gtk.connect(btn_new, "clicked", cb(on_new_tab), app_ptr);
        app.gtk.connect(btn_open, "clicked", cb(on_open), app_ptr);
        app.gtk.connect(btn_save, "clicked", cb(on_save), app_ptr);
        app.gtk
            .connect(btn_find, "clicked", cb(on_toggle_find), app_ptr);
        app.gtk
            .connect(find_entry, "activate", cb(on_find_activate), app_ptr);
        app.gtk
            .connect(mode_btn, "clicked", cb(on_toggle_mode), app_ptr);
        app.gtk
            .connect(theme_btn, "clicked", cb(on_toggle_theme), app_ptr);
        app.gtk.connect(
            notebook,
            "switch-page",
            std::mem::transmute::<unsafe extern "C" fn(GPointer, GPointer, u32, GPointer), GCallback>(
                on_switch_page,
            ),
            app_ptr,
        );

        if args.files.is_empty() {
            app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
        } else {
            for f in &args.files {
                app.open_path(f);
            }
            if app.tabs.is_empty() {
                app.add_tab(None, "", Encoding::Utf8, LineEnding::Lf);
            }
        }

        (app.gtk.gtk_widget_show_all)(window);
        (app.gtk.gtk_widget_set_visible)(find_box, 0);

        if app.ipc.is_some() {
            (app.gtk.g_timeout_add)(120, on_ipc_tick, app_ptr);
        }
        if args.benchmark_exit {
            (app.gtk.g_timeout_add)(40, on_benchmark_quit, app_ptr);
        }

        (app.gtk.gtk_main)();
        drop(app);
    }
    0
}
