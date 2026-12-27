//! Multi-tab main window for NoteZero: Per-Monitor V2 DPI scaling, Fluent 2 Command Bar,
//! Win32 EDIT with `EM_SETMARGINS` & `DarkMode_Explorer`, live OS theme/accent listeners,
//! embedded `IDI_APP_ICON`, crash-safe atomic save, external reload, and Reader/Split/Source.

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow, HBRUSH, HFONT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    EM_EMPTYUNDOBUFFER, EM_GETMODIFY, EM_LINEFROMCHAR, EM_LINEINDEX, EM_SETMODIFY, EM_SETREADONLY,
    EM_SETSEL,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Shell::DragAcceptFiles;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyAcceleratorTable, DestroyWindow, DispatchMessageW, GetMessageW,
    KillTimer, LoadCursorW, LoadImageW, PostQuitMessage, RegisterClassExW, SendMessageW, SetTimer,
    SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateAcceleratorW, TranslateMessage,
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HICON, IDC_ARROW, IMAGE_ICON,
    LR_DEFAULTSIZE, MSG, SW_SHOW, WM_SETREDRAW, WNDCLASSEXW, WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE,
};

use notezero::core::design_tokens::LayoutMetrics;
use notezero::core::encoding::{compute_stats, Encoding, LineEnding, TextStats};
use notezero::core::file_watch::FileStamp;
use notezero::core::find_in_files::is_tab_unsaved;
use notezero::core::reader::{DocFormat, Document, OutlineEntry};
use notezero::core::settings::{ReaderMode, Settings};
use notezero::core::undo::UndoStack;

use crate::win32::agent_ui::ClosedTab;
use crate::win32::app_events::wnd_proc;
use crate::win32::async_load::AsyncLoadManager;
use crate::win32::command_bar::CommandBarState;
use crate::win32::commands::read_edit_text_lf;
use crate::win32::dialogs::{
    create_tooltip_window, load_settings, set_portable_mode, update_tooltip_text,
};
use crate::win32::find_bar::FindBar;
pub(crate) use crate::win32::large_file::LARGE_FILE_THRESHOLD;
use crate::win32::large_file::{fast_utf16_crlf_nul, is_large_file, resolve_caret_byte_mode};
use crate::win32::menu::{build_accelerators, MenuTabState, PopupMenus};
use crate::win32::outline_bar::OutlineBarState;
use crate::win32::parity_features::{
    mark_content_edited, ParityState, RECOVERY_POLL_MS, TIMER_RECOVERY,
};
use crate::win32::reader_view::ReaderViewState;
use crate::win32::session_io::restore_session_tabs;
use crate::win32::single_instance::{try_forward_to_existing, MAIN_WINDOW_CLASS};
use crate::win32::tab_bar::TabBarState;
use crate::win32::theme::{
    apply_control_theme, apply_dark_titlebar, enable_dark_mode_menus, Palette, ReaderFonts, UiFonts,
};
use crate::win32::{to_wide, LaunchOptions};

pub(crate) const TIMER_FILE_WATCH: usize = 1;
pub(crate) const TIMER_CARET_SYNC: usize = 3;
pub(crate) const TIMER_LARGE_EDIT_SYNC: usize = 4;
pub(crate) const TIMER_HYDRATE_EDITOR: usize = 5;
const IDI_APP_ICON: usize = 1;

pub(crate) use crate::win32::status_bar::StatusNotice;

pub(crate) struct TabState {
    pub(crate) path: Option<String>,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) encoding: Encoding,
    pub(crate) line_ending: LineEnding,
    pub(crate) dirty: bool,
    pub(crate) meta_dirty: bool,
    pub(crate) editor_dirty: bool,
    pub(crate) editor_hydrated_bytes: usize,
    pub(crate) undo: UndoStack,
    pub(crate) format: DocFormat,
    pub(crate) doc: Option<Document>,
    pub(crate) doc_gen: u64,
    pub(crate) outline: Vec<OutlineEntry>,
    pub(crate) stats: TextStats,
    pub(crate) reader: ReaderViewState,
    pub(crate) file_stamp: Option<FileStamp>,
    pub(crate) conflict_notified_stamp: Option<FileStamp>,
    pub(crate) missing_notified: bool,
    pub(crate) follow_tail: bool,
    pub(crate) read_only: bool,
    pub(crate) bookmarks: notezero::core::bookmarks::BookmarkSet,
    pub(crate) fold: notezero::core::code_fold::FoldState,
    pub(crate) fold_cache: std::cell::RefCell<crate::win32::fold_ui::FoldUiCache>,
    pub(crate) cursor_byte: usize,
    pub(crate) cursor_line: usize,
    pub(crate) cursor_col: usize,
}

impl TabState {
    #[inline(never)]
    pub(crate) fn is_unsaved(&self) -> bool {
        is_tab_unsaved(self.dirty, self.meta_dirty, self.editor_dirty)
    }

    pub(crate) fn new_empty(settings: &Settings) -> Self {
        Self {
            path: None,
            title: "Untitled".to_owned(),
            text: String::new(),
            encoding: settings.default_encoding,
            line_ending: settings.default_line_ending,
            dirty: false,
            meta_dirty: false,
            editor_dirty: false,
            editor_hydrated_bytes: 0,
            undo: UndoStack::new(String::new()),
            format: DocFormat::PlainText,
            doc: None,
            doc_gen: 0,
            outline: Vec::new(),
            stats: compute_stats(""),
            reader: ReaderViewState::default(),
            file_stamp: None,
            conflict_notified_stamp: None,
            missing_notified: false,
            follow_tail: false,
            read_only: false,
            bookmarks: notezero::core::bookmarks::BookmarkSet::default(),
            fold: notezero::core::code_fold::FoldState::default(),
            fold_cache: std::cell::RefCell::default(),
            cursor_byte: 0,
            cursor_line: 1,
            cursor_col: 1,
        }
    }
}

pub(crate) struct AppState {
    pub(crate) hwnd: HWND,
    pub(crate) hinst: HINSTANCE,
    pub(crate) popup_menus: PopupMenus,
    pub(crate) editor: HWND,
    pub(crate) tooltip_hwnd: HWND,
    pub(crate) last_tooltip: String,
    pub(crate) hover_tracking: bool,
    pub(crate) dpi: u32,
    pub(crate) metrics: LayoutMetrics,
    pub(crate) ui_fonts: UiFonts,
    pub(crate) reader_fonts: ReaderFonts,
    pub(crate) editor_font: HFONT,
    pub(crate) editor_brush: HBRUSH,
    pub(crate) surface_brush: HBRUSH,
    pub(crate) settings: Settings,
    pub(crate) palette: Palette,
    pub(crate) tabs: Vec<TabState>,
    pub(crate) active: usize,
    pub(crate) tab_bar: TabBarState,
    pub(crate) command_bar: CommandBarState,
    pub(crate) find_bar: FindBar,
    pub(crate) outline_bar: OutlineBarState,
    pub(crate) status_notice: Option<StatusNotice>,
    pub(crate) selection_hint: Option<String>,
    pub(crate) session_dirty: bool,
    pub(crate) suppress_change: bool,
    pub(crate) last_sel_range: (u32, u32),
    pub(crate) split_ratio: f32,
    pub(crate) split_hover: bool,
    pub(crate) split_dragging: bool,
    pub(crate) parity: ParityState,
    pub(crate) closed_tabs: Vec<ClosedTab>,
    pub(crate) loader: AsyncLoadManager,
    pub(crate) focus: crate::win32::focus_ui::FocusModeState,
    pub(crate) is_richedit: bool,
    pub(crate) syntax_applied: bool,
    pub(crate) md_live_focus: Option<(usize, usize)>,
    pub(crate) bracket_pair_u16: Option<(i32, i32)>,
}

impl AppState {
    #[inline(never)]
    pub(crate) fn tab(&self) -> &TabState {
        &self.tabs[self.active]
    }

    #[inline(never)]
    pub(crate) fn tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active]
    }

    fn create_editor(&mut self) {
        let (hwnd, is_rich) = crate::win32::source_highlight::create_win32_editor(
            self.hwnd,
            self.hinst,
            self.settings.word_wrap,
            self.editor_font,
            &self.palette,
        );
        self.editor = hwnd;
        self.is_richedit = is_rich;
        self.syntax_applied = false;
        self.md_live_focus = None;
        self.bracket_pair_u16 = None;
        apply_control_theme(self.editor, self.palette.dark);
        self.apply_editor_margins();
    }

    pub(crate) fn update_tooltip(&mut self, text: Option<String>) {
        if self.tooltip_hwnd.is_null() {
            return;
        }
        let next = text.unwrap_or_default();
        if next == self.last_tooltip {
            return;
        }
        self.last_tooltip = next;
        update_tooltip_text(self.hwnd, self.tooltip_hwnd, &self.last_tooltip);
    }

    pub(crate) fn toggle_word_wrap(&mut self) {
        self.sync_from_editor();
        let saved_cursor = self.tab().cursor_byte;
        self.settings.word_wrap = !self.settings.word_wrap;
        unsafe {
            if !self.editor.is_null() {
                DestroyWindow(self.editor);
            }
        }
        self.create_editor();
        self.load_active_tab_into_editor();
        self.set_editor_selection(saved_cursor, saved_cursor);
        self.refresh_menus();
        self.layout_children();
        self.invalidate();
    }

    /// Queries Win32 `EDIT` for the 1-based `(line, col)` of `u16_pos` in $O(1)$ without
    /// copying or scanning the document buffer.
    pub(crate) fn editor_line_col(&self, u16_pos: u32) -> (usize, usize) {
        if self.editor.is_null() {
            return (1, 1);
        }
        let line_0 = unsafe { SendMessageW(self.editor, EM_LINEFROMCHAR, u16_pos as WPARAM, 0) };
        let line_start = unsafe { SendMessageW(self.editor, EM_LINEINDEX, line_0 as WPARAM, 0) };
        let line = (line_0.max(0) as usize) + 1;
        let col = ((u16_pos as isize) - line_start).max(0) as usize + 1;
        (line, col)
    }

    /// Reads the `EDIT` control caret offset and updates `tab.cursor_line`/`cursor_col` in O(1)
    /// without copying text (Break-UI #16). Returns `true` if the caret moved.
    pub(crate) fn poll_editor_caret(&mut self) -> bool {
        if self.editor.is_null() || self.settings.reader_mode == ReaderMode::Reader {
            return false;
        }
        let (start_u16, end_u16) = crate::win32::modal_util::editor_get_sel_u32(self.editor);
        if (start_u16, end_u16) == self.last_sel_range {
            return false;
        }
        self.last_sel_range = (start_u16, end_u16);
        let hint_changed =
            crate::win32::secret_ui::update_selection_inspector(self, start_u16, end_u16);
        let (line, col) = self.editor_line_col(start_u16);
        let is_rich = self.is_richedit;
        let tab = self.tab_mut();
        let moved = tab.cursor_line != line || tab.cursor_col != col;
        tab.cursor_line = line;
        tab.cursor_col = col;
        let mut changed = moved;
        let byte_pos = resolve_caret_byte_mode(
            &tab.text,
            start_u16 as usize,
            line,
            col,
            moved,
            tab.cursor_byte,
            is_rich,
        );
        if tab.cursor_byte != byte_pos {
            tab.cursor_byte = byte_pos;
            changed = true;
        }
        if changed {
            crate::win32::source_highlight::update_win32_bracket_highlight(self);
            crate::win32::focus_ui::center_editor_typewriter(self);
            crate::win32::focus_ui::update_focus_overlays(self);
        } else if self.md_live_focus.is_some() {
            crate::win32::source_highlight::update_win32_bracket_highlight(self);
        }
        changed || hint_changed
    }

    #[inline(never)]
    pub(crate) fn sync_from_editor(&mut self) {
        if self.editor.is_null() {
            return;
        }
        let modified = unsafe { SendMessageW(self.editor, EM_GETMODIFY, 0, 0) } != 0;
        let (start_u16, end_u16) = crate::win32::modal_util::editor_get_sel_u32(self.editor);
        self.last_sel_range = (start_u16, end_u16);
        let (line, col) = self.editor_line_col(start_u16);
        if !modified && !self.tab().editor_dirty {
            let is_rich = self.is_richedit;
            let tab = self.tab_mut();
            tab.cursor_line = line;
            tab.cursor_col = col;
            tab.cursor_byte = resolve_caret_byte_mode(
                &tab.text,
                start_u16 as usize,
                line,
                col,
                true,
                tab.cursor_byte,
                is_rich,
            );
            return;
        }
        let normalized_prefix = read_edit_text_lf(self.editor);
        let parse_now = self.settings.reader_mode != ReaderMode::Source;
        let is_rich = self.is_richedit;
        let tab = self.tab_mut();
        let (normalized, hydrated_prefix_len) =
            crate::win32::fold_ui::merge_or_reconcile_editor_text(tab, normalized_prefix);
        tab.editor_hydrated_bytes = hydrated_prefix_len;
        let mut changed = false;
        tab.editor_dirty = false;
        tab.cursor_line = line;
        tab.cursor_col = col;
        if tab.text != normalized {
            tab.text = normalized;
            tab.dirty = true;
            changed = true;
            if !is_large_file(tab.text.len()) {
                tab.undo.push(tab.text.clone());
            }
            tab.reparse(parse_now);
        }
        let (u16_pos, cur) = (start_u16 as usize, tab.cursor_byte);
        tab.cursor_byte =
            resolve_caret_byte_mode(&tab.text, u16_pos, line, col, true, cur, is_rich);
        if changed {
            mark_content_edited(self);
        }
        unsafe { SendMessageW(self.editor, EM_SETMODIFY, 0, 0) };
    }

    #[inline(never)]
    pub(crate) fn load_active_tab_into_editor(&mut self) {
        if is_large_file(self.tab().text.len()) && self.settings.word_wrap {
            self.settings.word_wrap = false;
            if !self.editor.is_null() {
                unsafe { DestroyWindow(self.editor) };
            }
            self.create_editor();
        }
        let total_len = self.tab().text.len();
        let (payload, initial_end) = crate::win32::fold_ui::editor_load_payload(self.tab());
        self.suppress_change = true;
        unsafe {
            SendMessageW(self.editor, WM_SETREDRAW, 0, 0);
            let wide = fast_utf16_crlf_nul(&payload);
            SetWindowTextW(self.editor, wide.as_ptr());
            drop(wide);
            SendMessageW(self.editor, EM_SETSEL, 0, 0);
            SendMessageW(self.editor, EM_SETMODIFY, 0, 0);
            SendMessageW(self.editor, EM_EMPTYUNDOBUFFER, 0, 0);
            SendMessageW(
                self.editor,
                EM_SETREADONLY,
                usize::from(self.tab().read_only),
                0,
            );
            SendMessageW(self.editor, WM_SETREDRAW, 1, 0);
            InvalidateRect(self.editor, std::ptr::null(), 1);
            if initial_end < total_len {
                SetTimer(self.hwnd, TIMER_HYDRATE_EDITOR, 16, None);
            } else {
                KillTimer(self.hwnd, TIMER_HYDRATE_EDITOR);
                if self.loader.has_in_flight() {
                    self.loader.retarget_in_flight(self.hwnd);
                } else {
                    self.loader.complete_bar(self.hwnd);
                }
            }
        }
        self.suppress_change = false;
        self.last_sel_range = (0, 0);
        self.selection_hint = None;
        {
            let tab = self.tab_mut();
            tab.editor_dirty = false;
            tab.editor_hydrated_bytes = initial_end;
            tab.cursor_line = 1;
            tab.cursor_col = 1;
        }
        self.bracket_pair_u16 = None;
        crate::win32::source_highlight::apply_win32_live_syntax(self);
        self.update_window_title();
        self.refresh_menus();
        crate::win32::find_bar::refresh_badge(self);
    }

    pub(crate) fn update_window_title(&self) {
        let t = self.tab();
        let title = to_wide(&format!(
            "{}{} - NoteZero",
            if t.is_unsaved() { "*" } else { "" },
            t.title
        ));
        unsafe { SetWindowTextW(self.hwnd, title.as_ptr()) };
    }

    #[inline(never)]
    pub(crate) fn refresh_menus(&self) {
        let t = self.tab();
        self.popup_menus.sync_checks(
            &self.settings,
            MenuTabState {
                enc: t.encoding,
                eol: t.line_ending,
                has_path: t.path.is_some(),
                follow_tail: t.follow_tail,
                read_only: t.read_only,
                has_closed_tabs: !self.closed_tabs.is_empty(),
                focus_mode: self.focus.focus_enabled,
                typewriter_mode: self.focus.typewriter_enabled,
                macro_recording: self.parity.macro_recorder.is_recording(),
            },
        );
    }
}

pub fn run_app(opts: LaunchOptions) -> i32 {
    if !opts.new_window && !opts.benchmark_exit && try_forward_to_existing(&opts.files) {
        return 0;
    }
    set_portable_mode(opts.portable);
    let class_name = to_wide(MAIN_WINDOW_CLASS);
    let (hinst, h_icon, h_icon_sm) = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let h = GetModuleHandleW(std::ptr::null());
        let id = IDI_APP_ICON as *const u16;
        (
            h,
            LoadImageW(h, id, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE) as HICON,
            LoadImageW(h, id, IMAGE_ICON, 16, 16, 0) as HICON,
        )
    };

    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: h_icon,
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: h_icon_sm,
    };
    unsafe { RegisterClassExW(&wc) };

    let mut settings = load_settings();
    if let Some(theme_override) = opts.theme_override {
        settings.theme = theme_override;
    }
    let palette = Palette::for_settings(settings.theme, settings.accent_mode);
    enable_dark_mode_menus(palette.dark);
    let title = to_wide("Untitled - NoteZero");

    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
            settings.window_x,
            settings.window_y,
            settings.window_w,
            settings.window_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(), // No classic white HMENU bar — Fluent 2 Command Bar replaces it
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return 1;
    }

    apply_dark_titlebar(hwnd, palette.dark);
    let initial_dpi = match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        d => d,
    };
    let metrics = LayoutMetrics::for_dpi(initial_dpi);
    let ui_fonts = UiFonts::create(initial_dpi);
    let reader_fonts = ReaderFonts::create(settings.zoom_percent, initial_dpi);
    let find_bar = FindBar::create(hwnd, hinst, ui_fonts.ui, palette.dark);
    let mut state = Box::new(AppState {
        hwnd,
        hinst,
        popup_menus: PopupMenus::build(),
        editor: std::ptr::null_mut(),
        tooltip_hwnd: create_tooltip_window(hwnd, hinst),
        last_tooltip: String::new(),
        hover_tracking: false,
        dpi: initial_dpi,
        metrics,
        ui_fonts,
        reader_fonts,
        editor_font: std::ptr::null_mut(),
        editor_brush: std::ptr::null_mut(),
        surface_brush: std::ptr::null_mut(),
        tabs: vec![TabState::new_empty(&settings)],
        settings,
        palette,
        active: 0,
        tab_bar: TabBarState::default(),
        command_bar: CommandBarState::default(),
        find_bar,
        outline_bar: OutlineBarState::default(),
        status_notice: None,
        selection_hint: None,
        session_dirty: false,
        suppress_change: false,
        last_sel_range: (0, 0),
        split_ratio: 0.5,
        split_hover: false,
        split_dragging: false,
        parity: ParityState::default(),
        closed_tabs: Vec::new(),
        loader: AsyncLoadManager::new(),
        focus: crate::win32::focus_ui::FocusModeState::default(),
        is_richedit: false,
        syntax_applied: false,
        md_live_focus: None,
        bracket_pair_u16: None,
    });
    if opts.files.iter().any(|p| {
        std::fs::metadata(p)
            .map(|m| is_large_file(m.len() as usize))
            .unwrap_or(false)
    }) {
        state.settings.word_wrap = false;
    }
    state.rebuild_fonts_and_brushes();
    state.create_editor();
    if opts.files.is_empty() {
        state.load_active_tab_into_editor();
        if !opts.benchmark_exit {
            restore_session_tabs(&mut state);
        }
    } else if opts.benchmark_exit {
        for path in &opts.files {
            state.open_file(path, opts.force_encoding);
        }
    } else {
        state.load_active_tab_into_editor();
    }
    state.layout_children();
    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        DragAcceptFiles(hwnd, 1);
        SetTimer(hwnd, TIMER_FILE_WATCH, 2000, None);
        SetTimer(hwnd, TIMER_RECOVERY, RECOVERY_POLL_MS, None);
        SetTimer(hwnd, TIMER_CARET_SYNC, 150, None);
    }
    if !opts.benchmark_exit {
        let state = unsafe { &mut *state_ptr };
        for path in &opts.files {
            state.open_file_async(path, opts.force_encoding);
        }
    }
    let haccel = build_accelerators();
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        if opts.benchmark_exit {
            PostQuitMessage(0);
        }
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if !crate::win32::find_bar::handle_message(&mut *state_ptr, &msg)
                && TranslateAcceleratorW(hwnd, haccel, &msg) == 0
            {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        DestroyAcceleratorTable(haccel);
    }
    msg.wParam as i32
}
