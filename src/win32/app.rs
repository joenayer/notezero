//! Multi-tab main window for NoteZero: Per-Monitor V2 DPI scaling, Fluent 2 Command Bar,
//! Win32 EDIT with `EM_SETMARGINS` & `DarkMode_Explorer`, live OS theme/accent listeners,
//! embedded `IDI_APP_ICON`, crash-safe atomic save, external reload, and Reader/Split/Source.

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, InvalidateRect, UpdateWindow, HBRUSH, HFONT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    EM_GETMODIFY, EM_GETSEL, EM_SETLIMITTEXT, EM_SETMARGINS, EM_SETMODIFY, TTF_IDISHWND,
    TTF_SUBCLASS, TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTTOOLINFOW,
};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Shell::DragAcceptFiles;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyAcceleratorTable, DestroyWindow, DispatchMessageW, GetClientRect,
    GetMessageW, LoadCursorW, LoadImageW, MoveWindow, PostQuitMessage, RegisterClassExW,
    SendMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
    TranslateAcceleratorW, TranslateMessage, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, EC_LEFTMARGIN,
    EC_RIGHTMARGIN, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, GWLP_USERDATA,
    HICON, HMENU, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, MSG, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_HIDE, SW_SHOW, WM_SETFONT, WM_SETREDRAW, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_HSCROLL,
    WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE, WS_VSCROLL,
};

use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::encoding::{
    compute_stats, convert_line_ending, to_utf16_crlf_nul, Encoding, LineEnding, TextStats,
};
use notezero::core::file_watch::FileStamp;
use notezero::core::reader::{DocFormat, Document};
use notezero::core::settings::{AccentMode, ReaderMode, Settings, ThemeMode};
use notezero::core::undo::UndoStack;

use crate::win32::app_events::wnd_proc;
use crate::win32::command_bar::CommandBarState;
use crate::win32::commands::{read_edit_text, utf16_offset_to_utf8_lf};
use crate::win32::dialogs::load_settings;
use crate::win32::find_bar::FindBar;
use crate::win32::menu::{build_accelerators, PopupMenus};
use crate::win32::outline_bar::OutlineBarState;
use crate::win32::reader_view::ReaderViewState;
use crate::win32::session_io::restore_session_tabs;
use crate::win32::tab_bar::{visible_tab_slots, TabBarState};
use crate::win32::theme::{
    apply_control_theme, apply_dark_titlebar, create_editor_font, enable_dark_mode_menus, Palette,
    ReaderFonts, UiFonts,
};
use crate::win32::{to_wide, LaunchOptions, IDC_EDITOR};

pub(crate) const TIMER_FILE_WATCH: usize = 1;
pub(crate) const TIMER_SESSION_FLUSH: usize = 2;
pub(crate) const TIMER_CARET_SYNC: usize = 3;
const IDI_APP_ICON: usize = 1;

pub(crate) struct StatusNotice {
    pub(crate) text: String,
    pub(crate) warning: bool,
}

impl StatusNotice {
    pub(crate) fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warning: false,
        }
    }

    pub(crate) fn warn(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warning: true,
        }
    }
}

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
    pub(crate) file_stamp: Option<FileStamp>,
    pub(crate) conflict_notified_stamp: Option<FileStamp>,
    pub(crate) missing_notified: bool,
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
            file_stamp: None,
            conflict_notified_stamp: None,
            missing_notified: false,
            cursor_byte: 0,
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
    pub(crate) session_dirty: bool,
    pub(crate) suppress_change: bool,
    pub(crate) last_cursor_u16: u32,
    pub(crate) split_ratio: f32,
    pub(crate) split_hover: bool,
    pub(crate) split_dragging: bool,
}

impl AppState {
    pub(crate) fn tab(&self) -> &TabState {
        &self.tabs[self.active]
    }

    pub(crate) fn tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active]
    }

    pub(crate) fn window_dpi(&self) -> u32 {
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            self.dpi.max(96)
        } else {
            dpi
        }
    }

    pub(crate) fn apply_editor_margins(&self) {
        if self.editor.is_null() {
            return;
        }
        let margin = (scale_dp(16, self.dpi).clamp(4, 255)) as usize;
        let lparam = (margin | (margin << 16)) as LPARAM;
        unsafe {
            SendMessageW(
                self.editor,
                EM_SETMARGINS,
                (EC_LEFTMARGIN | EC_RIGHTMARGIN) as WPARAM,
                lparam,
            );
        }
    }

    pub(crate) fn rebuild_fonts_and_brushes(&mut self) {
        let dpi = self.window_dpi();
        self.dpi = dpi;
        self.metrics = LayoutMetrics::for_dpi(dpi);
        let new_ui_fonts = UiFonts::create(dpi);
        let new_reader_fonts = ReaderFonts::create(self.settings.zoom_percent, dpi);
        let new_editor_font = create_editor_font(
            &self.settings.font_name,
            self.settings.font_size,
            self.settings.zoom_percent,
            dpi,
        );
        // Attach new fonts to child HWNDs before dropping/deleting the previous HFONTs.
        self.find_bar.update_font(new_ui_fonts.ui);
        self.find_bar.apply_theme(self.palette.dark);
        let old_editor_font = self.editor_font;
        self.editor_font = new_editor_font;
        unsafe {
            if !self.editor.is_null() {
                SendMessageW(self.editor, WM_SETFONT, self.editor_font as WPARAM, 1);
                apply_control_theme(self.editor, self.palette.dark);
                self.apply_editor_margins();
            }
            if !old_editor_font.is_null() {
                DeleteObject(old_editor_font);
            }
            if !self.editor_brush.is_null() {
                DeleteObject(self.editor_brush);
            }
            if !self.surface_brush.is_null() {
                DeleteObject(self.surface_brush);
            }
            self.editor_brush = CreateSolidBrush(self.palette.window_bg);
            self.surface_brush = CreateSolidBrush(self.palette.surface_bg);
        }
        self.ui_fonts = new_ui_fonts;
        self.reader_fonts = new_reader_fonts;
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
        let mut wide = to_wide(&self.last_tooltip);
        let mut ti: TTTOOLINFOW = unsafe { std::mem::zeroed() };
        ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
        ti.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
        ti.hwnd = self.hwnd;
        ti.uId = self.hwnd as usize;
        ti.lpszText = wide.as_mut_ptr();
        unsafe {
            SendMessageW(
                self.tooltip_hwnd,
                TTM_UPDATETIPTEXTW,
                0,
                (&mut ti as *mut TTTOOLINFOW) as LPARAM,
            );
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

    /// Reads the `EDIT` control caret offset and updates `tab.cursor_byte` without copying text
    /// when unmodified (Break-UI #16). Returns `true` if the caret moved.
    pub(crate) fn poll_editor_caret(&mut self) -> bool {
        if self.editor.is_null() || self.settings.reader_mode == ReaderMode::Reader {
            return false;
        }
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
        if start_u16 == self.last_cursor_u16 {
            return false;
        }
        self.last_cursor_u16 = start_u16;
        let byte_pos = utf16_crlf_offset_in_lf(&self.tab().text, start_u16 as usize);
        if self.tab().cursor_byte != byte_pos {
            self.tab_mut().cursor_byte = byte_pos;
            return true;
        }
        false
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
        self.last_cursor_u16 = start_u16;
        if !modified {
            // Break-UI #16: always update cursor_byte on caret navigation without editing
            let byte_pos = utf16_crlf_offset_in_lf(&self.tab().text, start_u16 as usize);
            self.tab_mut().cursor_byte = byte_pos;
            return;
        }
        let raw = read_edit_text(self.editor);
        let normalized = convert_line_ending(&raw, LineEnding::Lf);
        let parse_now = self.settings.reader_mode != ReaderMode::Source;
        let tab = self.tab_mut();
        let mut changed = false;
        if tab.text != normalized {
            tab.text = normalized;
            tab.dirty = true;
            changed = true;
            if tab.text.len() <= LARGE_FILE_THRESHOLD {
                tab.undo.push(tab.text.clone());
            }
            tab.reparse(parse_now);
        }
        tab.cursor_byte = utf16_offset_to_utf8_lf(&raw, start_u16 as usize);
        if changed {
            self.session_dirty = true;
        }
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
        self.last_cursor_u16 = 0;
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
        self.popup_menus
            .sync_checks(&self.settings, t.encoding, t.line_ending);
    }

    pub(crate) fn client_rect(&self) -> RECT {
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

    pub(crate) fn tab_bar_rect(&self) -> RECT {
        let cr = self.client_rect();
        RECT {
            left: cr.left,
            top: cr.top,
            right: cr.right,
            bottom: cr.top + self.metrics.tab_bar_h,
        }
    }

    pub(crate) fn command_bar_rect(&self) -> RECT {
        let cr = self.client_rect();
        let top = cr.top + self.metrics.tab_bar_h;
        RECT {
            left: cr.left,
            top,
            right: cr.right,
            bottom: top + self.metrics.command_bar_h,
        }
    }

    pub(crate) fn status_bar_rect(&self) -> Option<RECT> {
        if !self.settings.status_bar {
            return None;
        }
        let cr = self.client_rect();
        Some(RECT {
            left: cr.left,
            top: (cr.bottom - self.metrics.status_bar_h).max(0),
            right: cr.right,
            bottom: cr.bottom,
        })
    }

    fn content_rect(&self) -> RECT {
        let cr = self.client_rect();
        let top = self.metrics.tab_bar_h
            + self.metrics.command_bar_h
            + self.find_bar.height(&self.metrics);
        let bottom = (cr.bottom
            - if self.settings.status_bar {
                self.metrics.status_bar_h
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

    /// Break-UI #6: auto-collapse Outline below 720dp (880dp in Split view).
    pub(crate) fn outline_rect(&self) -> Option<RECT> {
        let area = self.content_rect();
        let min_w = if self.settings.reader_mode == ReaderMode::Split {
            self.metrics.split_outline_auto_collapse_w
        } else {
            self.metrics.outline_auto_collapse_w
        };
        if !self.settings.show_outline || (area.right - area.left) < min_w {
            return None;
        }
        Some(RECT {
            left: area.left,
            top: area.top,
            right: area.left + self.metrics.outline_w,
            bottom: area.bottom,
        })
    }

    pub(crate) fn main_pane_rect(&self) -> RECT {
        let area = self.content_rect();
        let left = if self.outline_rect().is_some() {
            area.left + self.metrics.outline_w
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

    pub(crate) fn split_divider_rect(&self) -> Option<RECT> {
        if self.settings.reader_mode != ReaderMode::Split {
            return None;
        }
        let area = self.main_pane_rect();
        let w = (area.right - area.left).max(1);
        let div_w = scale_dp(4, self.dpi).max(4);
        let ratio = self.split_ratio.clamp(0.25, 0.75);
        let split_x = area.left + ((w as f32) * ratio).round() as i32;
        let left = (split_x - div_w / 2).clamp(area.left, (area.right - div_w).max(area.left));
        Some(RECT {
            left,
            top: area.top,
            right: (left + div_w).min(area.right),
            bottom: area.bottom,
        })
    }

    pub(crate) fn reader_rect(&self) -> Option<RECT> {
        let area = self.main_pane_rect();
        match self.settings.reader_mode {
            ReaderMode::Source => None,
            ReaderMode::Reader => Some(area),
            ReaderMode::Split => {
                let left = self
                    .split_divider_rect()
                    .map_or((area.left + area.right) / 2, |d| d.right);
                Some(RECT {
                    left,
                    top: area.top,
                    right: area.right,
                    bottom: area.bottom,
                })
            }
        }
    }

    pub(crate) fn layout_children(&mut self) {
        let cr = self.client_rect();
        let slots = visible_tab_slots(self.tab_bar_rect(), self.tabs.len(), &self.metrics);
        self.tab_bar
            .ensure_visible(self.active, slots, self.tabs.len());

        if self.find_bar.visible {
            let fb_top = self.metrics.tab_bar_h + self.metrics.command_bar_h;
            self.find_bar.layout(
                RECT {
                    left: cr.left,
                    top: fb_top,
                    right: cr.right,
                    bottom: fb_top + self.find_bar.height(&self.metrics),
                },
                &self.metrics,
            );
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
                    let editor_w = self
                        .split_divider_rect()
                        .map_or(w / 2, |d| (d.left - area.left).max(1));
                    MoveWindow(self.editor, area.left, area.top, editor_w, h, 1);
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

    pub(crate) fn refresh_theme_from_settings(&mut self) {
        self.palette = Palette::for_settings(self.settings.theme, self.settings.accent_mode);
        enable_dark_mode_menus(self.palette.dark);
        apply_dark_titlebar(self.hwnd, self.palette.dark);
        self.rebuild_fonts_and_brushes();
        self.refresh_menus();
        self.invalidate();
    }

    pub(crate) fn apply_theme(&mut self, mode: ThemeMode) {
        self.settings.theme = mode;
        self.refresh_theme_from_settings();
    }

    pub(crate) fn apply_accent_mode(&mut self, accent_mode: AccentMode) {
        self.settings.accent_mode = accent_mode;
        self.refresh_theme_from_settings();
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

    pub(crate) fn handle_dpi_changed(&mut self, new_dpi: u32, suggested: Option<RECT>) {
        if new_dpi > 0 {
            self.dpi = new_dpi;
        }
        if let Some(r) = suggested {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    std::ptr::null_mut(),
                    r.left,
                    r.top,
                    (r.right - r.left).max(100),
                    (r.bottom - r.top).max(100),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        self.rebuild_fonts_and_brushes();
        self.layout_children();
        self.invalidate();
    }
}

fn utf16_crlf_offset_in_lf(lf_text: &str, u16_pos: usize) -> usize {
    let mut u16_seen = 0usize;
    let mut lf_bytes = 0usize;
    for ch in lf_text.chars() {
        if u16_seen >= u16_pos {
            break;
        }
        u16_seen += if ch == '\n' { 2 } else { ch.len_utf16() };
        lf_bytes += ch.len_utf8();
    }
    lf_bytes
}

fn create_tooltip_window(hwnd: HWND, hinst: HINSTANCE) -> HWND {
    let cls = to_wide("tooltips_class32");
    let tt = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            std::ptr::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            hwnd,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if !tt.is_null() {
        let mut empty = to_wide("");
        let mut ti: TTTOOLINFOW = unsafe { std::mem::zeroed() };
        ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
        ti.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
        ti.hwnd = hwnd;
        ti.uId = hwnd as usize;
        ti.lpszText = empty.as_mut_ptr();
        unsafe {
            SendMessageW(tt, TTM_ADDTOOLW, 0, (&mut ti as *mut TTTOOLINFOW) as LPARAM);
        }
    }
    tt
}

pub fn run_app(opts: LaunchOptions) -> i32 {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let class_name = to_wide("NoteZeroMainWindow");
    let h_icon = unsafe {
        LoadImageW(
            hinst,
            IDI_APP_ICON as *const u16,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE,
        ) as HICON
    };
    let h_icon_sm =
        unsafe { LoadImageW(hinst, IDI_APP_ICON as *const u16, IMAGE_ICON, 16, 16, 0) as HICON };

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
    unsafe {
        RegisterClassExW(&wc);
    }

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
    let initial_dpi = {
        let d = unsafe { GetDpiForWindow(hwnd) };
        if d == 0 {
            96
        } else {
            d
        }
    };
    let metrics = LayoutMetrics::for_dpi(initial_dpi);
    let ui_fonts = UiFonts::create(initial_dpi);
    let reader_fonts = ReaderFonts::create(settings.zoom_percent, initial_dpi);
    let find_bar = FindBar::create(hwnd, hinst, ui_fonts.ui, palette.dark);
    let tooltip_hwnd = create_tooltip_window(hwnd, hinst);
    let popup_menus = PopupMenus::build();
    let initial_tab = TabState::new_empty(&settings);

    let mut state = Box::new(AppState {
        hwnd,
        hinst,
        popup_menus,
        editor: std::ptr::null_mut(),
        tooltip_hwnd,
        last_tooltip: String::new(),
        hover_tracking: false,
        dpi: initial_dpi,
        metrics,
        ui_fonts,
        reader_fonts,
        editor_font: std::ptr::null_mut(),
        editor_brush: std::ptr::null_mut(),
        surface_brush: std::ptr::null_mut(),
        settings,
        palette,
        tabs: vec![initial_tab],
        active: 0,
        tab_bar: TabBarState::default(),
        command_bar: CommandBarState::default(),
        find_bar,
        outline_bar: OutlineBarState::default(),
        status_notice: None,
        session_dirty: false,
        suppress_change: false,
        last_cursor_u16: 0,
        split_ratio: 0.5,
        split_hover: false,
        split_dragging: false,
    });
    state.rebuild_fonts_and_brushes();
    state.create_editor();
    state.load_active_tab_into_editor();

    if opts.files.is_empty() && !opts.benchmark_exit {
        restore_session_tabs(&mut state);
    } else {
        for path in &opts.files {
            state.open_file(path, opts.force_encoding);
        }
    }
    state.layout_children();

    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
        DragAcceptFiles(hwnd, 1);
        SetTimer(hwnd, TIMER_FILE_WATCH, 2000, None);
        SetTimer(hwnd, TIMER_SESSION_FLUSH, 5000, None);
        SetTimer(hwnd, TIMER_CARET_SYNC, 200, None);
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
