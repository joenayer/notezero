//! Native Win32 Command Palette (`Ctrl+K` / `Ctrl+Shift+P`) powered by
//! `notezero::core::command_palette::fuzzy_score` over commands, open tabs, and recent files.

use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, SetBkColor,
    SetTextColor, UpdateWindow, HBRUSH, HDC, PAINTSTRUCT,
};
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, VK_DOWN, VK_ESCAPE, VK_NEXT, VK_PRIOR, VK_RETURN, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, LoadCursorW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, EN_CHANGE, ES_AUTOHSCROLL, GWLP_USERDATA,
    HMENU, IDC_ARROW, LBN_DBLCLK, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, LB_ADDSTRING, LB_GETCURSEL,
    LB_RESETCONTENT, LB_SETCURSEL, MSG, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT,
    WM_CTLCOLORLISTBOX, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WM_SETFONT, WNDCLASSEXW,
    WS_BORDER, WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use notezero::core::command_palette::fuzzy_score;
use notezero::core::design_tokens::scale_dp;

use crate::win32::app::AppState;
use crate::win32::theme::{apply_dark_titlebar, Palette, UiFonts};
use crate::win32::{
    from_wide, to_wide, IDM_EDIT_CASE_LOWER, IDM_EDIT_CASE_TITLE, IDM_EDIT_CASE_UPPER,
    IDM_EDIT_CLEAN_AI, IDM_EDIT_COPY_REDACTED, IDM_EDIT_COPY_RICH, IDM_EDIT_DEDUPE_LINES,
    IDM_EDIT_DUPLICATE_LINE, IDM_EDIT_FIND, IDM_EDIT_FONT, IDM_EDIT_FORMAT_JSON, IDM_EDIT_GOTO,
    IDM_EDIT_MD_BOLD, IDM_EDIT_MD_CODE, IDM_EDIT_MD_FORMAT_TABLE, IDM_EDIT_MD_INSERT_TABLE,
    IDM_EDIT_MD_ITALIC, IDM_EDIT_MD_TABLE_ALIGN, IDM_EDIT_MOVE_LINE_DOWN, IDM_EDIT_MOVE_LINE_UP,
    IDM_EDIT_PASTE_CLEAN, IDM_EDIT_READ_ONLY, IDM_EDIT_REMOVE_EMPTY, IDM_EDIT_REPLACE,
    IDM_EDIT_SETTINGS, IDM_EDIT_SORT_ASC, IDM_EDIT_SORT_DESC, IDM_EDIT_TRIM_TRAILING,
    IDM_FILE_AUTO_SAVE, IDM_FILE_CLOSE_OTHERS, IDM_FILE_CLOSE_RIGHT, IDM_FILE_CLOSE_TAB,
    IDM_FILE_COMPARE_DISK, IDM_FILE_COPY_PATH, IDM_FILE_EXPORT_HTML, IDM_FILE_NEW_TAB,
    IDM_FILE_OPEN, IDM_FILE_OPEN_FOLDER, IDM_FILE_PRINT, IDM_FILE_REOPEN_CLOSED, IDM_FILE_SAVE,
    IDM_FILE_SAVE_ALL, IDM_FILE_SAVE_AS, IDM_VIEW_FOLLOW_TAIL, IDM_VIEW_LINE_NUMBERS,
    IDM_VIEW_MASK_SECRETS, IDM_VIEW_MODE_READER, IDM_VIEW_MODE_SOURCE, IDM_VIEW_MODE_SPLIT,
    IDM_VIEW_OUTLINE, IDM_VIEW_STATUS_BAR, IDM_VIEW_SYNC_SCROLL, IDM_VIEW_THEME_DARK,
    IDM_VIEW_THEME_LIGHT, IDM_VIEW_THEME_PAPER, IDM_VIEW_THEME_SYSTEM, IDM_VIEW_WORD_WRAP,
    IDM_VIEW_ZOOM_IN, IDM_VIEW_ZOOM_OUT, IDM_VIEW_ZOOM_RESET,
};

const IDC_PALETTE_SEARCH: usize = 6201;
const IDC_PALETTE_LIST: usize = 6202;

static REGISTER_CLASS: Once = Once::new();

#[derive(Clone)]
enum PaletteAction {
    Command(usize),
    SwitchTab(usize),
    OpenRecent(String),
    OpenAtLine(String, usize),
}

#[derive(Clone)]
struct PaletteEntry {
    label: String,
    action: PaletteAction,
}

struct PaletteDlgState {
    hwnd: HWND,
    search_hwnd: HWND,
    list_hwnd: HWND,
    palette: Palette,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
    all_entries: Vec<PaletteEntry>,
    filtered: Vec<usize>,
    chosen: Option<PaletteAction>,
    closed: bool,
}

impl PaletteDlgState {
    fn read_query(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.search_hwnd).max(0) as usize;
            let mut buf = vec![0u16; len + 1];
            if len > 0 {
                GetWindowTextW(self.search_hwnd, buf.as_mut_ptr(), buf.len() as i32);
            }
            from_wide(&buf)
        }
    }

    fn refilter(&mut self) {
        let q = self.read_query();
        let mut scored: Vec<(i32, usize)> = self
            .all_entries
            .iter()
            .enumerate()
            .filter_map(|(idx, e)| fuzzy_score(&q, &e.label).map(|s| (s, idx)))
            .collect();
        notezero::core::compact_sort_by(&mut scored, |a, b| {
            b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1))
        });

        self.filtered.clear();
        unsafe {
            SendMessageW(self.list_hwnd, LB_RESETCONTENT, 0, 0);
        }
        for (_, idx) in scored.into_iter().take(48) {
            self.filtered.push(idx);
            let w = to_wide(&self.all_entries[idx].label);
            unsafe {
                SendMessageW(self.list_hwnd, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
            }
        }
        if self.filtered.is_empty() {
            let empty = to_wide("No matching commands, tabs, or recent files");
            unsafe {
                SendMessageW(self.list_hwnd, LB_ADDSTRING, 0, empty.as_ptr() as LPARAM);
            }
        } else {
            unsafe {
                SendMessageW(self.list_hwnd, LB_SETCURSEL, 0, 0);
            }
        }
    }

    fn move_selection(&self, delta: isize) {
        if self.filtered.is_empty() {
            return;
        }
        let cur = unsafe { SendMessageW(self.list_hwnd, LB_GETCURSEL, 0, 0) };
        let len = self.filtered.len() as isize;
        let next = if cur < 0 {
            0
        } else {
            (cur + delta).rem_euclid(len)
        };
        unsafe {
            SendMessageW(self.list_hwnd, LB_SETCURSEL, next as WPARAM, 0);
        }
    }

    fn accept_selection(&mut self) {
        if self.filtered.is_empty() {
            return;
        }
        let cur = unsafe { SendMessageW(self.list_hwnd, LB_GETCURSEL, 0, 0) };
        if cur >= 0 {
            if let Some(&entry_idx) = self.filtered.get(cur as usize) {
                self.chosen = Some(self.all_entries[entry_idx].action.clone());
            }
        }
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

fn build_entries(app: &AppState) -> Vec<PaletteEntry> {
    let commands: &[(&str, usize)] = &[
        ("File: New Tab (Ctrl+N)", IDM_FILE_NEW_TAB),
        ("File: Open... (Ctrl+O)", IDM_FILE_OPEN),
        ("File: Save (Ctrl+S)", IDM_FILE_SAVE),
        ("File: Save As... (Ctrl+Shift+S)", IDM_FILE_SAVE_AS),
        ("File: Save All (Ctrl+Alt+S)", IDM_FILE_SAVE_ALL),
        ("File: Toggle Auto-Save", IDM_FILE_AUTO_SAVE),
        ("File: Compare with Disk", IDM_FILE_COMPARE_DISK),
        ("File: Export HTML... (Ctrl+E)", IDM_FILE_EXPORT_HTML),
        ("File: Print / Save as PDF... (Ctrl+P)", IDM_FILE_PRINT),
        (
            "File: Reopen Closed Tab (Ctrl+Shift+T)",
            IDM_FILE_REOPEN_CLOSED,
        ),
        ("File: Close Tab (Ctrl+W)", IDM_FILE_CLOSE_TAB),
        ("File: Close Other Tabs", IDM_FILE_CLOSE_OTHERS),
        ("File: Close Tabs to the Right", IDM_FILE_CLOSE_RIGHT),
        ("File: Copy File Path", IDM_FILE_COPY_PATH),
        ("File: Open Containing Folder", IDM_FILE_OPEN_FOLDER),
        ("Edit: Clean AI Output (Ctrl+Shift+K)", IDM_EDIT_CLEAN_AI),
        (
            "Edit: Duplicate Line / Selection (Ctrl+D)",
            IDM_EDIT_DUPLICATE_LINE,
        ),
        ("Edit: Move Line Up (Ctrl+Shift+Up)", IDM_EDIT_MOVE_LINE_UP),
        (
            "Edit: Move Line Down (Ctrl+Shift+Down)",
            IDM_EDIT_MOVE_LINE_DOWN,
        ),
        ("Edit: Sort Lines Ascending", IDM_EDIT_SORT_ASC),
        ("Edit: Sort Lines Descending", IDM_EDIT_SORT_DESC),
        ("Edit: Remove Duplicate Lines", IDM_EDIT_DEDUPE_LINES),
        ("Edit: Remove Empty Lines", IDM_EDIT_REMOVE_EMPTY),
        ("Edit: Trim Trailing Whitespace", IDM_EDIT_TRIM_TRAILING),
        (
            "Edit: Convert Case to UPPERCASE (Ctrl+Shift+U)",
            IDM_EDIT_CASE_UPPER,
        ),
        (
            "Edit: Convert Case to lowercase (Ctrl+Shift+L)",
            IDM_EDIT_CASE_LOWER,
        ),
        ("Edit: Convert Case to Title Case", IDM_EDIT_CASE_TITLE),
        ("Format: Markdown Bold (Ctrl+B)", IDM_EDIT_MD_BOLD),
        ("Format: Markdown Italic (Ctrl+I)", IDM_EDIT_MD_ITALIC),
        (
            "Format: Markdown Inline Code (Ctrl+Shift+E)",
            IDM_EDIT_MD_CODE,
        ),
        (
            "Format: MD Table Insert (Ctrl+Alt+T)",
            IDM_EDIT_MD_INSERT_TABLE,
        ),
        (
            "Format: MD Format Table (Ctrl+Alt+G)",
            IDM_EDIT_MD_FORMAT_TABLE,
        ),
        ("Format: MD Col Align (Ctrl+Alt+A)", IDM_EDIT_MD_TABLE_ALIGN),
        ("Edit: Toggle Read-Only Mode", IDM_EDIT_READ_ONLY),
        ("Edit: Pretty JSON (Ctrl+Shift+J)", IDM_EDIT_FORMAT_JSON),
        ("Edit: Copy Rich Text (Ctrl+Shift+C)", IDM_EDIT_COPY_RICH),
        ("Edit: Copy Redacted (Mask Secrets)", IDM_EDIT_COPY_REDACTED),
        ("Edit: Paste Clean (Ctrl+Shift+V)", IDM_EDIT_PASTE_CLEAN),
        ("Edit: Find... (Ctrl+F)", IDM_EDIT_FIND),
        ("Edit: Replace... (Ctrl+H)", IDM_EDIT_REPLACE),
        ("Edit: Go to Line... (Ctrl+G)", IDM_EDIT_GOTO),
        ("Edit: Font...", IDM_EDIT_FONT),
        ("Edit: Settings... (Ctrl+,)", IDM_EDIT_SETTINGS),
        ("View: Reader View (Ctrl+1)", IDM_VIEW_MODE_READER),
        ("View: Split View (Ctrl+2)", IDM_VIEW_MODE_SPLIT),
        ("View: Source View (Ctrl+3)", IDM_VIEW_MODE_SOURCE),
        (
            "View: Toggle Document Outline (Ctrl+Shift+O)",
            IDM_VIEW_OUTLINE,
        ),
        (
            "View: Toggle Follow File / Tail (Ctrl+Alt+F)",
            IDM_VIEW_FOLLOW_TAIL,
        ),
        ("View: Toggle Mask Detected Secrets", IDM_VIEW_MASK_SECRETS),
        ("View: Toggle Word Wrap (Alt+Z)", IDM_VIEW_WORD_WRAP),
        ("View: Toggle Sync Split Scroll", IDM_VIEW_SYNC_SCROLL),
        ("View: Toggle Status Bar", IDM_VIEW_STATUS_BAR),
        ("View: Toggle Line Numbers", IDM_VIEW_LINE_NUMBERS),
        ("View: Zoom In (Ctrl++)", IDM_VIEW_ZOOM_IN),
        ("View: Zoom Out (Ctrl+-)", IDM_VIEW_ZOOM_OUT),
        ("View: Restore Default Zoom (Ctrl+0)", IDM_VIEW_ZOOM_RESET),
        ("Theme: System Default", IDM_VIEW_THEME_SYSTEM),
        ("Theme: Light Mica", IDM_VIEW_THEME_LIGHT),
        ("Theme: Dark Mica", IDM_VIEW_THEME_DARK),
        ("Theme: Warm Paper", IDM_VIEW_THEME_PAPER),
    ];

    let mut out =
        Vec::with_capacity(commands.len() + app.tabs.len() + app.settings.recent_files.len());
    for &(label, id) in commands {
        out.push(PaletteEntry {
            label: label.to_owned(),
            action: PaletteAction::Command(id),
        });
    }
    for (idx, tab) in app.tabs.iter().enumerate() {
        out.push(PaletteEntry {
            label: format!("Tab: {}", tab.title),
            action: PaletteAction::SwitchTab(idx),
        });
    }
    for (label, path, line) in crate::win32::secret_ui::collect_backlink_items(app) {
        out.push(PaletteEntry {
            label,
            action: PaletteAction::OpenAtLine(path, line),
        });
    }
    for recent in &app.settings.recent_files {
        out.push(PaletteEntry {
            label: format!("Recent: {recent}"),
            action: PaletteAction::OpenRecent(recent.clone()),
        });
    }
    out
}

/// Opens the native fuzzy Command Palette (`Ctrl+K` / `Ctrl+Shift+P`).
pub(crate) fn show_command_palette(app: &mut AppState) {
    let entries = build_entries(app);
    run_palette_modal(
        app,
        "Command Palette — Type to filter commands, tabs, or recent files",
        entries,
    );
}

/// Opens the native fuzzy Quick Open file switcher (`Ctrl+Alt+O`) over the workspace tree,
/// including lightweight `#tag` and open `todo:` PKM rollups (zero SQLite).
pub(crate) fn show_quick_open_palette(app: &mut AppState) {
    let entries: Vec<PaletteEntry> = crate::win32::secret_ui::collect_quick_open_items(app)
        .into_iter()
        .map(|(label, path, line)| PaletteEntry {
            label,
            action: PaletteAction::OpenAtLine(path, line),
        })
        .collect();
    let title = format!(
        "Quick Open — {} ({} items; type #tag or todo:)",
        app.parity.workspace.tree.root_name(),
        entries.len()
    );
    run_palette_modal(app, &title, entries);
}

fn run_palette_modal(app: &mut AppState, title_str: &str, entries: Vec<PaletteEntry>) {
    let hinst = app.hinst;
    let owner = app.hwnd;
    let dpi = app.window_dpi();
    let cls = to_wide("NoteZeroCommandPalette");

    REGISTER_CLASS.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(palette_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        unsafe {
            RegisterClassExW(&wc);
        }
    });

    let client_w = scale_dp(540, dpi);
    let client_h = scale_dp(380, dpi);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE;
    let mut adj = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut adj, style, 0, 0, dpi);
    }
    let win_w = adj.right - adj.left;
    let win_h = adj.bottom - adj.top;

    let mut owner_r = RECT {
        left: 120,
        top: 80,
        right: 920,
        bottom: 680,
    };
    unsafe {
        let _ = GetWindowRect(owner, &mut owner_r);
    }
    let pos_x = (owner_r.left + ((owner_r.right - owner_r.left) - win_w) / 2).max(20);
    let pos_y = (owner_r.top + scale_dp(64, dpi)).max(20);

    let title = to_wide(title_str);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            pos_x,
            pos_y,
            win_w,
            win_h,
            owner,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }

    apply_dark_titlebar(hwnd, app.palette.dark);
    let fonts = UiFonts::create(dpi);
    let pad = scale_dp(12, dpi);
    let search_h = scale_dp(30, dpi);
    let gap = scale_dp(8, dpi);
    let list_y = pad + search_h + gap;
    let list_h = (client_h - list_y - pad).max(scale_dp(120, dpi));

    let edit_cls = to_wide("EDIT");
    let empty_w = to_wide("");
    let search_hwnd = unsafe {
        CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            empty_w.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            pad,
            pad,
            client_w - pad * 2,
            search_h,
            hwnd,
            IDC_PALETTE_SEARCH as HMENU,
            hinst,
            std::ptr::null(),
        )
    };
    let list_cls = to_wide("LISTBOX");
    let list_hwnd = unsafe {
        CreateWindowExW(
            0,
            list_cls.as_ptr(),
            empty_w.as_ptr(),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_VSCROLL
                | WS_TABSTOP
                | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32,
            pad,
            list_y,
            client_w - pad * 2,
            list_h,
            hwnd,
            IDC_PALETTE_LIST as HMENU,
            hinst,
            std::ptr::null(),
        )
    };
    unsafe {
        SendMessageW(search_hwnd, WM_SETFONT, fonts.ui as WPARAM, 1);
        SendMessageW(list_hwnd, WM_SETFONT, fonts.ui as WPARAM, 1);
    }

    let bg_brush = unsafe { CreateSolidBrush(app.palette.window_bg) };
    let surface_brush = unsafe { CreateSolidBrush(app.palette.surface_bg) };
    let mut dlg = PaletteDlgState {
        hwnd,
        search_hwnd,
        list_hwnd,
        palette: app.palette,
        bg_brush,
        surface_brush,
        all_entries: entries,
        filtered: Vec::new(),
        chosen: None,
        closed: false,
    };
    dlg.refilter();

    app.parity.modal_open = true;
    let state_ptr = (&mut dlg as *mut PaletteDlgState) as isize;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
        EnableWindow(owner, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetFocus(search_hwnd);

        let mut msg: MSG = std::mem::zeroed();
        loop {
            if dlg.closed {
                break;
            }
            let ret = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
            if ret == 0 {
                PostQuitMessage(msg.wParam as i32);
                break;
            }
            if ret < 0 {
                break;
            }
            if msg.message == WM_KEYDOWN {
                let vk = msg.wParam as u16;
                if vk == VK_ESCAPE {
                    DestroyWindow(hwnd);
                    continue;
                }
                if vk == VK_DOWN {
                    dlg.move_selection(1);
                    continue;
                }
                if vk == VK_UP {
                    dlg.move_selection(-1);
                    continue;
                }
                if vk == VK_PRIOR {
                    dlg.move_selection(-8);
                    continue;
                }
                if vk == VK_NEXT {
                    dlg.move_selection(8);
                    continue;
                }
                if vk == VK_RETURN {
                    dlg.accept_selection();
                    continue;
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
        DeleteObject(bg_brush);
        DeleteObject(surface_brush);
    }
    app.parity.modal_open = false;

    if let Some(action) = dlg.chosen {
        match action {
            PaletteAction::Command(cmd_id) => app.handle_command(cmd_id, 0),
            PaletteAction::SwitchTab(idx) => {
                if idx < app.tabs.len() {
                    app.select_tab(idx);
                }
            }
            PaletteAction::OpenRecent(path) => app.open_file_async(&path, None),
            PaletteAction::OpenAtLine(path, line) => {
                crate::win32::secret_ui::open_file_at_line(app, &path, line)
            }
        }
    }
}

unsafe extern "system" fn palette_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut PaletteDlgState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let st = unsafe { &mut *ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut cr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                GetClientRect(hwnd, &mut cr);
                FillRect(hdc, &cr, st.surface_brush);
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = wparam as HDC;
            unsafe {
                SetTextColor(hdc, st.palette.text_primary);
                SetBkColor(hdc, st.palette.window_bg);
            }
            st.bg_brush as LRESULT
        }
        WM_COMMAND => {
            let cmd_id = wparam & 0xFFFF;
            let notify = ((wparam >> 16) & 0xFFFF) as u16;
            if cmd_id == IDC_PALETTE_SEARCH && notify == EN_CHANGE as u16 {
                st.refilter();
                unsafe {
                    InvalidateRect(st.list_hwnd, std::ptr::null(), 0);
                }
            } else if cmd_id == IDC_PALETTE_LIST && notify == LBN_DBLCLK as u16 {
                st.accept_selection();
            }
            0
        }
        WM_CLOSE => {
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            st.closed = true;
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
