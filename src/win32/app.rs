//! Multi-tab main window for NoteZero: Win32 EDIT (`EM_SETLIMITTEXT(0)`), Word Wrap toggle,
//! dark-mode owner-drawn status bar, drag-and-drop, crash-safe atomic save, external file
//! auto-reload on `WM_ACTIVATEAPP`, `.LOG` auto-timestamp, and Reader/Split/Source modes.

use std::time::SystemTime;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HBRUSH, HDC,
    HFONT, InvalidateRect, PAINTSTRUCT, ScreenToClient, SetBkColor, SetTextColor, UpdateWindow,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{EM_GETMODIFY, EM_GETSEL, EM_SETLIMITTEXT, EM_SETMODIFY};
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, HDROP, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyAcceleratorTable, DestroyWindow,
    DispatchMessageW, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, GWLP_USERDATA,
    GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowRect, HMENU, IDC_ARROW, LoadCursorW,
    MSG, MoveWindow, PostQuitMessage, RegisterClassW, SW_HIDE, SW_SHOW, SendMessageW,
    SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateAcceleratorW, TranslateMessage,
    WM_ACTIVATEAPP, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEWHEEL, WM_PAINT, WM_SETFONT,
    WM_SETREDRAW, WM_SIZE, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_HSCROLL, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE, WS_VSCROLL,
};

use notezero::core::encoding::{
    Encoding, LineEnding, TextStats, compute_stats, convert_line_ending, cursor_line_col,
    to_utf16_crlf_nul,
};
use notezero::core::reader::{
    DocFormat, Document, extract_outline, toggle_task_line,
};
use notezero::core::security::is_safe_link;
use notezero::core::settings::{ReaderMode, Settings, ThemeMode};
use notezero::core::undo::UndoStack;

use crate::win32::commands::{read_edit_text, utf16_offset_to_utf8_lf};
use crate::win32::dialogs::{SaveChoice, load_settings, prompt_save_changes, save_settings};
use crate::win32::find_bar::FindBar;
use crate::win32::menu::{
    STATUS_BAR_HEIGHT, StatusInfo, build_accelerators, build_menu_bar, paint_status_bar,
    sync_menu_checks,
};
use crate::win32::outline_bar::{OUTLINE_WIDTH, OutlineBarState, paint_outline_bar};
use crate::win32::reader_view::{ReaderHit, ReaderViewState, paint_reader_view};
use crate::win32::tab_bar::{TAB_BAR_HEIGHT, TabHit, TabSummary, hit_test_tab_bar, paint_tab_bar};
use crate::win32::theme::{Palette, apply_dark_titlebar};
use crate::win32::{IDC_EDITOR, LaunchOptions, to_wide};

/// Files larger than 1 MiB auto-disable Win32 `EDIT` word wrap (avoiding $O(N^2)$ layout
/// freezes) and skip duplicating full-buffer `UndoStack` snapshots.
pub(crate) const LARGE_FILE_THRESHOLD: usize = 1024 * 1024;

pub(crate) struct TabState {
    pub(crate) path: Option<String>,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) encoding: Encoding,
    pub(crate) line_ending: LineEnding,
    pub(crate) dirty: bool,
    pub(crate) undo: UndoStack,
    pub(crate) format: DocFormat,
    pub(crate) doc: Option<Document>,
    pub(crate) stats: TextStats,
    pub(crate) reader: ReaderViewState,
    pub(crate) last_mtime: Option<SystemTime>,
    pub(crate) cursor_byte: usize,
}

impl TabState {
    pub(crate) fn new_empty(settings: &Settings) -> Self {
        Self {
            path: None,
            title: "Untitled".to_owned(),
            text: String::new(),
            encoding: settings.default_encoding,
            line_ending: settings.default_line_ending,
            dirty: false,
            undo: UndoStack::new(String::new()),
            format: DocFormat::PlainText,
            doc: None,
            stats: compute_stats(""),
            reader: ReaderViewState::default(),
            last_mtime: None,
            cursor_byte: 0,
        }
    }
}

pub(crate) struct AppState {
    pub(crate) hwnd: HWND,
    pub(crate) hinst: HINSTANCE,
    pub(crate) hmenu: HMENU,
    pub(crate) editor: HWND,
    pub(crate) ui_font: HFONT,
    pub(crate) editor_font: HFONT,
    pub(crate) editor_brush: HBRUSH,
    pub(crate) surface_brush: HBRUSH,
    pub(crate) settings: Settings,
    pub(crate) palette: Palette,
    pub(crate) tabs: Vec<TabState>,
    pub(crate) active: usize,
    pub(crate) find_bar: FindBar,
    pub(crate) outline_bar: OutlineBarState,
    pub(crate) status_notice: Option<String>,
    pub(crate) suppress_change: bool,
}

impl AppState {
    pub(crate) fn tab(&self) -> &TabState {
        &self.tabs[self.active]
    }

    pub(crate) fn tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active]
    }

    pub(crate) fn rebuild_fonts_and_brushes(&mut self) {
        unsafe {
            if !self.editor_font.is_null() {
                DeleteObject(self.editor_font);
            }
            if !self.editor_brush.is_null() {
                DeleteObject(self.editor_brush);
            }
            if !self.surface_brush.is_null() {
                DeleteObject(self.surface_brush);
            }
            let pt = (self.settings.font_size as f32 * (self.settings.zoom_percent as f32 / 100.0))
                .round()
                .clamp(7.0, 96.0) as i32;
            let height = -((pt * 96) / 72);
            let face = to_wide(&self.settings.font_name);
            self.editor_font =
                CreateFontW(height, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, face.as_ptr());
            self.editor_brush = CreateSolidBrush(self.palette.window_bg);
            self.surface_brush = CreateSolidBrush(self.palette.surface_bg);
            if !self.editor.is_null() {
                SendMessageW(self.editor, WM_SETFONT, self.editor_font as WPARAM, 1);
            }
        }
    }

    fn create_editor(&mut self) {
        let style = WS_CHILD
            | WS_VSCROLL
            | (ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32
            | if self.settings.word_wrap {
                0
            } else {
                WS_HSCROLL | ES_AUTOHSCROLL as u32
            };
        let cls = to_wide("EDIT");
        let empty = to_wide("");
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                cls.as_ptr(),
                empty.as_ptr(),
                style,
                0,
                0,
                100,
                100,
                self.hwnd,
                IDC_EDITOR as HMENU,
                self.hinst,
                std::ptr::null(),
            );
            SendMessageW(hwnd, EM_SETLIMITTEXT, 0, 0);
            SendMessageW(hwnd, WM_SETFONT, self.editor_font as WPARAM, 1);
            self.editor = hwnd;
        }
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

    pub(crate) fn sync_from_editor(&mut self) {
        if self.editor.is_null() {
            return;
        }
        let modified = unsafe { SendMessageW(self.editor, EM_GETMODIFY, 0, 0) } != 0;
        let mut start_u16: u32 = 0;
        let mut end_u16: u32 = 0;
        unsafe {
            SendMessageW(
                self.editor,
                EM_GETSEL,
                (&mut start_u16 as *mut u32) as WPARAM,
                (&mut end_u16 as *mut u32) as LPARAM,
            );
        }
        if !modified {
            if start_u16 == 0 {
                self.tab_mut().cursor_byte = 0;
            }
            return;
        }
        let raw = read_edit_text(self.editor);
        let normalized = convert_line_ending(&raw, LineEnding::Lf);
        let parse_now = self.settings.reader_mode != ReaderMode::Source;
        let tab = self.tab_mut();
        if tab.text != normalized {
            tab.text = normalized;
            tab.dirty = true;
            if tab.text.len() <= LARGE_FILE_THRESHOLD {
                tab.undo.push(tab.text.clone());
            }
            tab.reparse(parse_now);
        }
        tab.cursor_byte = utf16_offset_to_utf8_lf(&raw, start_u16 as usize);
        unsafe {
            SendMessageW(self.editor, EM_SETMODIFY, 0, 0);
        }
    }

    pub(crate) fn load_active_tab_into_editor(&mut self) {
        if self.tab().text.len() > LARGE_FILE_THRESHOLD && self.settings.word_wrap {
            self.settings.word_wrap = false;
            unsafe {
                if !self.editor.is_null() {
                    DestroyWindow(self.editor);
                }
            }
            self.create_editor();
        }
        self.suppress_change = true;
        unsafe {
            SendMessageW(self.editor, WM_SETREDRAW, 0, 0);
            let wide = to_utf16_crlf_nul(&self.tab().text);
            SetWindowTextW(self.editor, wide.as_ptr());
            drop(wide);
            SendMessageW(self.editor, EM_SETMODIFY, 0, 0);
            SendMessageW(self.editor, WM_SETREDRAW, 1, 0);
            InvalidateRect(self.editor, std::ptr::null(), 1);
        }
        self.suppress_change = false;
        self.update_window_title();
        self.refresh_menus();
    }

    pub(crate) fn update_window_title(&self) {
        let t = self.tab();
        let prefix = if t.dirty { "*" } else { "" };
        let title = to_wide(&format!("{prefix}{} - NoteZero", t.title));
        unsafe {
            SetWindowTextW(self.hwnd, title.as_ptr());
        }
    }

    pub(crate) fn refresh_menus(&self) {
        let t = self.tab();
        sync_menu_checks(self.hmenu, &self.settings, t.encoding, t.line_ending);
    }

    fn client_rect(&self) -> RECT {
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        unsafe {
            GetClientRect(self.hwnd, &mut r);
        }
        r
    }

    fn content_rect(&self) -> RECT {
        let cr = self.client_rect();
        let top = TAB_BAR_HEIGHT + self.find_bar.height();
        let bottom = (cr.bottom
            - if self.settings.status_bar {
                STATUS_BAR_HEIGHT
            } else {
                0
            })
        .max(top + 20);
        RECT {
            left: cr.left,
            top,
            right: cr.right,
            bottom,
        }
    }

    pub(crate) fn outline_rect(&self) -> Option<RECT> {
        let area = self.content_rect();
        if !self.settings.show_outline || (area.right - area.left) < 460 {
            return None;
        }
        Some(RECT {
            left: area.left,
            top: area.top,
            right: area.left + OUTLINE_WIDTH,
            bottom: area.bottom,
        })
    }

    fn main_pane_rect(&self) -> RECT {
        let area = self.content_rect();
        let left = if self.outline_rect().is_some() {
            area.left + OUTLINE_WIDTH
        } else {
            area.left
        };
        RECT {
            left,
            top: area.top,
            right: area.right,
            bottom: area.bottom,
        }
    }

    pub(crate) fn reader_rect(&self) -> Option<RECT> {
        let area = self.main_pane_rect();
        match self.settings.reader_mode {
            ReaderMode::Source => None,
            ReaderMode::Reader => Some(area),
            ReaderMode::Split => {
                let mid = (area.left + area.right) / 2;
                Some(RECT {
                    left: mid,
                    top: area.top,
                    right: area.right,
                    bottom: area.bottom,
                })
            }
        }
    }

    pub(crate) fn layout_children(&mut self) {
        let cr = self.client_rect();
        if self.find_bar.visible {
            self.find_bar.layout(RECT {
                left: cr.left,
                top: TAB_BAR_HEIGHT,
                right: cr.right,
                bottom: TAB_BAR_HEIGHT + self.find_bar.height(),
            });
        }
        let area = self.main_pane_rect();
        let h = (area.bottom - area.top).max(1);
        let w = (area.right - area.left).max(1);
        unsafe {
            match self.settings.reader_mode {
                ReaderMode::Source => {
                    MoveWindow(self.editor, area.left, area.top, w, h, 1);
                    ShowWindow(self.editor, SW_SHOW);
                }
                ReaderMode::Split => {
                    let half = w / 2;
                    MoveWindow(self.editor, area.left, area.top, half, h, 1);
                    ShowWindow(self.editor, SW_SHOW);
                }
                ReaderMode::Reader => {
                    ShowWindow(self.editor, SW_HIDE);
                }
            }
        }
        self.tab_mut().reader.clamp_scroll(h);
    }

    pub(crate) fn invalidate(&self) {
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    pub(crate) fn apply_theme(&mut self, mode: ThemeMode) {
        self.settings.theme = mode;
        self.palette = Palette::for_mode(mode);
        apply_dark_titlebar(self.hwnd, self.palette.dark);
        self.rebuild_fonts_and_brushes();
        self.refresh_menus();
        self.invalidate();
    }

    pub(crate) fn set_reader_mode(&mut self, mode: ReaderMode) {
        self.sync_from_editor();
        self.settings.reader_mode = mode;
        self.refresh_menus();
        self.layout_children();
        self.invalidate();
    }

    pub(crate) fn new_tab(&mut self) {
        self.sync_from_editor();
        self.tabs.push(TabState::new_empty(&self.settings));
        self.active = self.tabs.len() - 1;
        self.load_active_tab_into_editor();
        self.layout_children();
        self.invalidate();
    }

    pub(crate) fn select_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() || idx == self.active {
            return;
        }
        self.sync_from_editor();
        self.active = idx;
        self.load_active_tab_into_editor();
        self.layout_children();
        self.invalidate();
    }

    fn handle_paint(&mut self) {
        let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
        let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
        let cr = self.client_rect();

        let tab_summaries: Vec<TabSummary> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| TabSummary {
                title: t.title.clone(),
                badge: t.format.badge(),
                dirty: t.dirty,
                active: i == self.active,
            })
            .collect();
        paint_tab_bar(
            hdc,
            RECT {
                left: cr.left,
                top: cr.top,
                right: cr.right,
                bottom: TAB_BAR_HEIGHT,
            },
            &tab_summaries,
            self.settings.reader_mode,
            self.settings.show_outline,
            &self.palette,
        );

        if self.find_bar.visible {
            let fb_r = RECT {
                left: cr.left,
                top: TAB_BAR_HEIGHT,
                right: cr.right,
                bottom: TAB_BAR_HEIGHT + self.find_bar.height(),
            };
            unsafe {
                FillRect(hdc, &fb_r, self.surface_brush);
            }
        }

        if let Some(rr) = self.reader_rect() {
            let query = if self.find_bar.visible {
                self.find_bar.query()
            } else {
                String::new()
            };
            let palette = self.palette;
            let zoom = self.settings.zoom_percent;
            let tab = &mut self.tabs[self.active];
            let _ = tab.ensure_doc();
            if let Some(ref doc) = tab.doc {
                paint_reader_view(hdc, rr, doc, &mut tab.reader, &palette, zoom, &query);
            }
        }

        if let Some(or) = self.outline_rect() {
            let palette = self.palette;
            let mode = self.settings.reader_mode;
            let (entries, active_line) = {
                let tab = &mut self.tabs[self.active];
                let entries = extract_outline(tab.ensure_doc());
                let active_ln = if mode == ReaderMode::Source {
                    cursor_line_col(&tab.text, tab.cursor_byte).0
                } else {
                    tab.reader.active_outline_line(&entries)
                };
                (entries, active_ln)
            };
            paint_outline_bar(
                hdc,
                or,
                &entries,
                active_line,
                &mut self.outline_bar,
                &palette,
            );
        }

        if self.settings.status_bar {
            let sb_r = RECT {
                left: cr.left,
                top: (cr.bottom - STATUS_BAR_HEIGHT).max(0),
                right: cr.right,
                bottom: cr.bottom,
            };
            let tab = self.tab();
            let (line, col) = cursor_line_col(&tab.text, tab.cursor_byte);
            let info = StatusInfo {
                line,
                col,
                stats: tab.stats,
                zoom_percent: self.settings.zoom_percent,
                eol: tab.line_ending,
                encoding: tab.encoding,
                badge: tab.format.badge(),
                notice: self.status_notice.as_deref(),
            };
            paint_status_bar(hdc, sb_r, &self.palette, &info);
        }

        unsafe {
            EndPaint(self.hwnd, &ps);
        }
    }

    fn handle_click(&mut self, x: i32, y: i32) {
        self.status_notice = None;
        let cr = self.client_rect();
        let tab_rect = RECT {
            left: cr.left,
            top: cr.top,
            right: cr.right,
            bottom: TAB_BAR_HEIGHT,
        };
        match hit_test_tab_bar(tab_rect, self.tabs.len(), x, y) {
            TabHit::ToggleOutline => {
                self.toggle_outline();
                return;
            }
            TabHit::CopyRichText => {
                self.copy_rich_text();
                return;
            }
            TabHit::SelectTab(i) => {
                self.select_tab(i);
                return;
            }
            TabHit::CloseTab(i) => {
                self.close_tab(i);
                return;
            }
            TabHit::NewTab => {
                self.new_tab();
                return;
            }
            TabHit::SetMode(m) => {
                self.set_reader_mode(m);
                return;
            }
            TabHit::None => {}
        }

        if let Some(line) = self.outline_bar.hit_test(x, y) {
            self.jump_to_source_line(line);
            return;
        }

        if let Some(hit) = self.tab().reader.hit_test(x, y) {
            match hit {
                ReaderHit::Link(url) => {
                    if is_safe_link(&url) {
                        let verb = to_wide("open");
                        let target = to_wide(&url);
                        unsafe {
                            ShellExecuteW(
                                self.hwnd,
                                verb.as_ptr(),
                                target.as_ptr(),
                                std::ptr::null(),
                                std::ptr::null(),
                                SW_SHOW,
                            );
                        }
                    }
                }
                ReaderHit::TaskCheckbox(line_1based) => {
                    if let Some(updated) = toggle_task_line(&self.tab().text, line_1based) {
                        let parse_now = self.settings.reader_mode != ReaderMode::Source;
                        let tab = self.tab_mut();
                        tab.text = updated.clone();
                        tab.dirty = true;
                        if tab.text.len() <= LARGE_FILE_THRESHOLD {
                            tab.undo.push(updated);
                        }
                        tab.reparse(parse_now);
                        self.load_active_tab_into_editor();
                        self.invalidate();
                    }
                }
            }
        }
    }
}

pub fn run_app(opts: LaunchOptions) -> i32 {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class_name = to_wide("NoteZeroMainWindow");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: std::ptr::null_mut(),
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    unsafe {
        RegisterClassW(&wc);
    }

    let settings = load_settings();
    let palette = Palette::for_mode(settings.theme);
    let hmenu = build_menu_bar();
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
            hmenu,
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return 1;
    }

    apply_dark_titlebar(hwnd, palette.dark);
    let ui_face = to_wide("Segoe UI");
    let ui_font =
        unsafe { CreateFontW(-13, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 5, 0, ui_face.as_ptr()) };
    let find_bar = FindBar::create(hwnd, hinst, ui_font);
    let initial_tab = TabState::new_empty(&settings);

    let mut state = Box::new(AppState {
        hwnd,
        hinst,
        hmenu,
        editor: std::ptr::null_mut(),
        ui_font,
        editor_font: std::ptr::null_mut(),
        editor_brush: std::ptr::null_mut(),
        surface_brush: std::ptr::null_mut(),
        settings,
        palette,
        tabs: vec![initial_tab],
        active: 0,
        find_bar,
        outline_bar: OutlineBarState::default(),
        status_notice: None,
        suppress_change: false,
    });
    state.rebuild_fonts_and_brushes();
    state.create_editor();
    state.load_active_tab_into_editor();

    for path in &opts.files {
        state.open_file(path, opts.force_encoding);
    }
    state.layout_children();

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        DragAcceptFiles(hwnd, 1);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
    }

    if opts.benchmark_exit {
        unsafe {
            PostQuitMessage(0);
        }
    }

    let haccel = build_accelerators();
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    unsafe {
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if TranslateAcceleratorW(hwnd, haccel, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        DestroyAcceleratorTable(haccel);
    }
    msg.wParam as i32
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AppState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };

    match msg {
        WM_SIZE => {
            state.layout_children();
            state.invalidate();
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            state.handle_paint();
            0
        }
        WM_COMMAND => {
            let cmd_id = wparam & 0xFFFF;
            let notify = ((wparam >> 16) & 0xFFFF) as u16;
            state.handle_command(cmd_id, notify);
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_click(x, y);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16 as i32;
            let step = -(delta / 120) * 60;
            let mut pt = POINT {
                x: (lparam & 0xFFFF) as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
            };
            unsafe {
                ScreenToClient(hwnd, &mut pt);
            }
            if let Some(or) = state.outline_rect() {
                if pt.x >= or.left && pt.x < or.right && pt.y >= or.top && pt.y < or.bottom {
                    state.outline_bar.scroll_by(step / 2, (or.bottom - or.top).max(1));
                    state.invalidate();
                    return 0;
                }
            }
            if let Some(rr) = state.reader_rect() {
                let vh = (rr.bottom - rr.top).max(1);
                state.tab_mut().reader.scroll_by(step, vh);
                state.invalidate();
            }
            0
        }
        WM_KEYDOWN => {
            if wparam as u16 == VK_ESCAPE && state.find_bar.visible {
                state.find_bar.close();
                state.layout_children();
                state.invalidate();
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            unsafe {
                SetTextColor(hdc, state.palette.text_primary);
                SetBkColor(hdc, state.palette.window_bg);
            }
            state.editor_brush as LRESULT
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            let child = lparam as HWND;
            if state.find_bar.is_child_control(child) {
                unsafe {
                    SetTextColor(hdc, state.palette.text_primary);
                    SetBkColor(hdc, state.palette.surface_bg);
                }
                return state.surface_brush as LRESULT;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DROPFILES => {
            state.handle_drop_files(wparam as HDROP);
            0
        }
        WM_ACTIVATEAPP => {
            if wparam != 0 {
                state.check_external_reload();
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            state.sync_from_editor();
            for i in 0..state.tabs.len() {
                if state.tabs[i].dirty {
                    match prompt_save_changes(hwnd, &state.tabs[i].title) {
                        SaveChoice::Save => {
                            if !state.save_tab(i, false) {
                                return 0;
                            }
                        }
                        SaveChoice::Cancel => return 0,
                        SaveChoice::DontSave => {}
                    }
                }
            }
            let mut wr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                if GetWindowRect(hwnd, &mut wr) != 0 {
                    state.settings.window_x = wr.left;
                    state.settings.window_y = wr.top;
                    state.settings.window_w = (wr.right - wr.left).max(320);
                    state.settings.window_h = (wr.bottom - wr.top).max(240);
                }
            }
            save_settings(&state.settings);
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(ptr);
                if !boxed.ui_font.is_null() {
                    DeleteObject(boxed.ui_font);
                }
                if !boxed.editor_font.is_null() {
                    DeleteObject(boxed.editor_font);
                }
                if !boxed.editor_brush.is_null() {
                    DeleteObject(boxed.editor_brush);
                }
                if !boxed.surface_brush.is_null() {
                    DeleteObject(boxed.surface_brush);
                }
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
