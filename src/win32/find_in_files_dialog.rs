//! Native Fluent 2 Win32 Find in Files modal dialog (`Ctrl+Shift+F`).
//!
//! Supports recursive folder search, comma/semicolon glob include/exclude filters,
//! Case / Whole Word / Regex / Extended toggles, open-tab buffer priority, and
//! click/Enter-to-open `file:line:col` directly in a NoteZero tab.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, SetBkColor, SetTextColor,
    UpdateWindow, HBRUSH, HDC, PAINTSTRUCT,
};
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, ES_AUTOHSCROLL,
    GWLP_USERDATA, HMENU, LBN_DBLCLK, LBS_NOTIFY, LB_GETCURSEL, LB_RESETCONTENT, MSG, SW_SHOW,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WM_SETFONT, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::find_in_files::{FileMatch, FindInFilesOptions};
use notezero::core::search::SearchMode;

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::find_in_files_worker::{
    drain_stale_fif_messages, format_fif_status, is_ctrl_checked, populate_fif_listbox,
    read_ctrl_text, register_fif_window_class, set_ctrl_text, spawn_fif_search, FifWorkerResult,
    WM_APP_FIF_DONE,
};
use crate::win32::theme::{apply_control_theme, apply_dark_titlebar, Palette};
use crate::win32::to_wide;

const IDC_FIF_QUERY: usize = 6401;
const IDC_FIF_DIR: usize = 6402;
const IDC_FIF_INCLUDE: usize = 6403;
const IDC_FIF_EXCLUDE: usize = 6404;
const IDC_FIF_CASE: usize = 6405;
const IDC_FIF_WORD: usize = 6406;
const IDC_FIF_REGEX: usize = 6407;
const IDC_FIF_EXTENDED: usize = 6408;
const IDC_FIF_SEARCH: usize = 6409;
const IDC_FIF_OPEN: usize = 6410;
const IDC_FIF_CLOSE: usize = 6411;
const IDC_FIF_SUMMARY: usize = 6412;
const IDC_FIF_LIST: usize = 6413;

static REGISTER_FIF_CLASS: Once = Once::new();

struct FifDlgState {
    hwnd: HWND,
    query_hwnd: HWND,
    dir_hwnd: HWND,
    include_hwnd: HWND,
    exclude_hwnd: HWND,
    case_hwnd: HWND,
    word_hwnd: HWND,
    regex_hwnd: HWND,
    extended_hwnd: HWND,
    search_btn_hwnd: HWND,
    summary_hwnd: HWND,
    list_hwnd: HWND,
    palette: Palette,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
    open_buffers: Arc<[(PathBuf, String)]>,
    results: Vec<FileMatch>,
    chosen: Option<FileMatch>,
    generation: u64,
    active_cancel: Option<Arc<AtomicBool>>,
    closed: bool,
}

impl FifDlgState {
    fn cancel_active_search(&mut self, status: Option<&str>) {
        if let Some(flag) = self.active_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.generation = self.generation.wrapping_add(1);
        set_ctrl_text(self.search_btn_hwnd, "Search");
        if let Some(msg) = status {
            set_ctrl_text(self.summary_hwnd, msg);
        }
    }

    fn on_search_button(&mut self) {
        if self.active_cancel.is_some() {
            self.cancel_active_search(Some("Search cancelled."));
        } else {
            self.start_search();
        }
    }

    fn start_search(&mut self) {
        self.cancel_active_search(None);
        let query = read_ctrl_text(self.query_hwnd);
        if query.is_empty() {
            self.results.clear();
            unsafe {
                SendMessageW(self.list_hwnd, LB_RESETCONTENT, 0, 0);
            }
            set_ctrl_text(self.summary_hwnd, "Enter a search term and press Search.");
            return;
        }
        let dir = read_ctrl_text(self.dir_hwnd);
        let mut opts = FindInFilesOptions::new(PathBuf::from(dir.trim()), &query);
        opts.include_globs = read_ctrl_text(self.include_hwnd);
        opts.exclude_globs = read_ctrl_text(self.exclude_hwnd);
        opts.search_opts.case_sensitive = is_ctrl_checked(self.case_hwnd);
        opts.search_opts.whole_word = is_ctrl_checked(self.word_hwnd);
        opts.mode = if is_ctrl_checked(self.regex_hwnd) {
            SearchMode::Regex
        } else if is_ctrl_checked(self.extended_hwnd) {
            SearchMode::Extended
        } else {
            SearchMode::Normal
        };

        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        set_ctrl_text(self.search_btn_hwnd, "Cancel");
        set_ctrl_text(
            self.summary_hwnd,
            "Searching… (click Cancel or Esc to stop)",
        );
        spawn_fif_search(
            self.hwnd,
            self.generation,
            opts,
            Arc::clone(&self.open_buffers),
            cancel,
        );
    }

    fn finish_search(&mut self, res: FifWorkerResult) {
        if self.closed || res.generation != self.generation || res.summary.cancelled {
            return;
        }
        self.active_cancel = None;
        set_ctrl_text(self.search_btn_hwnd, "Search");
        let status = format_fif_status(&res.summary);
        self.results = res.summary.matches;
        unsafe {
            populate_fif_listbox(self.list_hwnd, &self.results);
        }
        set_ctrl_text(self.summary_hwnd, &status);
    }

    fn accept_selected(&mut self) {
        let sel = unsafe { SendMessageW(self.list_hwnd, LB_GETCURSEL, 0, 0) };
        if sel >= 0 {
            if let Some(m) = self.results.get(sel as usize) {
                self.chosen = Some(m.clone());
                unsafe {
                    DestroyWindow(self.hwnd);
                }
            }
        }
    }
}

/// Opens the Find in Files dialog (`Ctrl+Shift+F`) and opens the chosen `file:line:col` in a tab.
pub(crate) fn show_find_in_files_dialog(app: &mut AppState) {
    app.sync_from_editor();
    let default_dir = app
        .tab()
        .path
        .as_deref()
        .and_then(|p| Path::new(p).parent())
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_default();

    let open_buffers: Vec<(PathBuf, String)> = app
        .tabs
        .iter()
        .filter_map(|t| t.path.as_ref().map(|p| (PathBuf::from(p), t.text.clone())))
        .collect();

    let hinst = app.hinst;
    let owner = app.hwnd;
    let dpi = app.window_dpi();
    let cls = to_wide("NoteZeroFindInFiles");

    REGISTER_FIF_CLASS.call_once(|| unsafe {
        register_fif_window_class(hinst, &cls, Some(fif_wnd_proc));
    });

    let cw = scale_dp(680, dpi);
    let ch = scale_dp(470, dpi);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let mut wr = RECT {
        left: 0,
        top: 0,
        right: cw,
        bottom: ch,
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut wr, style, 0, 0, dpi);
    }
    let ww = wr.right - wr.left;
    let wh = wr.bottom - wr.top;
    let mut or = RECT {
        left: 0,
        top: 0,
        right: 800,
        bottom: 600,
    };
    unsafe {
        GetWindowRect(owner, &mut or);
    }
    let wx = or.left + ((or.right - or.left) - ww) / 2;
    let wy = or.top + ((or.bottom - or.top) - wh) / 2;

    let mut dlg = Box::new(FifDlgState {
        hwnd: std::ptr::null_mut(),
        query_hwnd: std::ptr::null_mut(),
        dir_hwnd: std::ptr::null_mut(),
        include_hwnd: std::ptr::null_mut(),
        exclude_hwnd: std::ptr::null_mut(),
        case_hwnd: std::ptr::null_mut(),
        word_hwnd: std::ptr::null_mut(),
        regex_hwnd: std::ptr::null_mut(),
        extended_hwnd: std::ptr::null_mut(),
        search_btn_hwnd: std::ptr::null_mut(),
        summary_hwnd: std::ptr::null_mut(),
        list_hwnd: std::ptr::null_mut(),
        palette: app.palette,
        bg_brush: unsafe { CreateSolidBrush(app.palette.window_bg) },
        surface_brush: unsafe { CreateSolidBrush(app.palette.surface_bg) },
        open_buffers: Arc::from(open_buffers),
        results: Vec::new(),
        chosen: None,
        generation: 0,
        active_cancel: None,
        closed: false,
    });

    let title = to_wide("Find in Files");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            wx,
            wy,
            ww,
            wh,
            owner,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        unsafe {
            DeleteObject(dlg.bg_brush);
            DeleteObject(dlg.surface_brush);
        }
        return;
    }
    dlg.hwnd = hwnd;
    apply_dark_titlebar(hwnd, app.palette.dark);

    let font = app.ui_fonts.ui;
    let pad = scale_dp(12, dpi);
    let lbl_w = scale_dp(76, dpi);
    let edit_h = scale_dp(24, dpi);
    let row_gap = scale_dp(30, dpi);
    let full_edit_w = cw - pad * 2 - lbl_w;

    let make_ctrl =
        |class: &str, text: &str, st: u32, x: i32, y: i32, w: i32, h: i32, id: usize| {
            let c = to_wide(class);
            let t = to_wide(text);
            unsafe {
                let child = CreateWindowExW(
                    0,
                    c.as_ptr(),
                    t.as_ptr(),
                    WS_CHILD | WS_VISIBLE | st,
                    x,
                    y,
                    w,
                    h,
                    hwnd,
                    id as HMENU,
                    hinst,
                    std::ptr::null(),
                );
                SendMessageW(child, WM_SETFONT, font as WPARAM, 1);
                apply_control_theme(child, app.palette.dark);
                child
            }
        };

    let y0 = pad;
    make_ctrl("STATIC", "Find what:", 0, pad, y0 + 3, lbl_w, edit_h, 0);
    dlg.query_hwnd = make_ctrl(
        "EDIT",
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        pad + lbl_w,
        y0,
        full_edit_w,
        edit_h,
        IDC_FIF_QUERY,
    );

    let y1 = y0 + row_gap;
    make_ctrl("STATIC", "Folder:", 0, pad, y1 + 3, lbl_w, edit_h, 0);
    dlg.dir_hwnd = make_ctrl(
        "EDIT",
        &default_dir,
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        pad + lbl_w,
        y1,
        full_edit_w,
        edit_h,
        IDC_FIF_DIR,
    );

    let y2 = y1 + row_gap;
    let half_w = (full_edit_w - lbl_w - pad) / 2;
    make_ctrl("STATIC", "Include:", 0, pad, y2 + 3, lbl_w, edit_h, 0);
    dlg.include_hwnd = make_ctrl(
        "EDIT",
        "*.rs, *.md, *.txt",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        pad + lbl_w,
        y2,
        half_w,
        edit_h,
        IDC_FIF_INCLUDE,
    );
    let x_exc = pad + lbl_w + half_w + pad;
    make_ctrl("STATIC", "Exclude:", 0, x_exc, y2 + 3, lbl_w, edit_h, 0);
    dlg.exclude_hwnd = make_ctrl(
        "EDIT",
        "",
        WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
        x_exc + lbl_w,
        y2,
        cw - pad - (x_exc + lbl_w),
        edit_h,
        IDC_FIF_EXCLUDE,
    );

    let y3 = y2 + row_gap;
    let chk_w = scale_dp(102, dpi);
    let chk_st = WS_TABSTOP | BS_AUTOCHECKBOX as u32;
    dlg.case_hwnd = make_ctrl(
        "BUTTON",
        "Match case",
        chk_st,
        pad,
        y3,
        chk_w,
        edit_h,
        IDC_FIF_CASE,
    );
    dlg.word_hwnd = make_ctrl(
        "BUTTON",
        "Whole word",
        chk_st,
        pad + chk_w,
        y3,
        chk_w,
        edit_h,
        IDC_FIF_WORD,
    );
    dlg.regex_hwnd = make_ctrl(
        "BUTTON",
        "Regex (.*)",
        chk_st,
        pad + chk_w * 2,
        y3,
        chk_w,
        edit_h,
        IDC_FIF_REGEX,
    );
    dlg.extended_hwnd = make_ctrl(
        "BUTTON",
        "Extended (\\n)",
        chk_st,
        pad + chk_w * 3,
        y3,
        chk_w + scale_dp(12, dpi),
        edit_h,
        IDC_FIF_EXTENDED,
    );
    let btn_w = scale_dp(96, dpi);
    dlg.search_btn_hwnd = make_ctrl(
        "BUTTON",
        "Search",
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        cw - pad - btn_w,
        y3 - 2,
        btn_w,
        edit_h + 2,
        IDC_FIF_SEARCH,
    );

    let y4 = y3 + row_gap;
    dlg.summary_hwnd = make_ctrl(
        "STATIC",
        "Enter a search term and press Search (or Enter).",
        0,
        pad,
        y4,
        cw - pad * 2,
        scale_dp(20, dpi),
        IDC_FIF_SUMMARY,
    );

    let y5 = y4 + scale_dp(24, dpi);
    let btn_h = scale_dp(28, dpi);
    let list_h = (ch - y5 - btn_h - pad * 2).max(scale_dp(120, dpi));
    dlg.list_hwnd = make_ctrl(
        "LISTBOX",
        "",
        WS_BORDER | WS_VSCROLL | WS_TABSTOP | LBS_NOTIFY as u32,
        pad,
        y5,
        cw - pad * 2,
        list_h,
        IDC_FIF_LIST,
    );

    let y_btn = ch - pad - btn_h;
    make_ctrl(
        "BUTTON",
        "Open Selected",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        cw - pad - btn_w * 2 - pad,
        y_btn,
        btn_w + scale_dp(10, dpi),
        btn_h,
        IDC_FIF_OPEN,
    );
    make_ctrl(
        "BUTTON",
        "Close",
        WS_TABSTOP | BS_PUSHBUTTON as u32,
        cw - pad - btn_w,
        y_btn,
        btn_w,
        btn_h,
        IDC_FIF_CLOSE,
    );

    let dlg_ptr = Box::into_raw(dlg);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, dlg_ptr as isize);
        EnableWindow(owner, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetFocus((*dlg_ptr).query_hwnd);
        SendMessageW((*dlg_ptr).query_hwnd, EM_SETSEL, 0, -1);

        let mut msg: MSG = std::mem::zeroed();
        while !(*dlg_ptr).closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN {
                if msg.wParam == VK_ESCAPE as WPARAM {
                    DestroyWindow(hwnd);
                    continue;
                }
                if msg.wParam == VK_RETURN as WPARAM {
                    if msg.hwnd == (*dlg_ptr).list_hwnd {
                        (*dlg_ptr).accept_selected();
                    } else {
                        (*dlg_ptr).start_search();
                    }
                    continue;
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        drain_stale_fif_messages();
        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
        let final_dlg = Box::from_raw(dlg_ptr);
        DeleteObject(final_dlg.bg_brush);
        DeleteObject(final_dlg.surface_brush);

        if let Some(m) = final_dlg.chosen {
            let path_str = m.path.to_string_lossy().into_owned();
            app.open_file(&path_str, None);
            app.jump_to_source_line(m.line_1based);
            app.status_notice = Some(StatusNotice::info(format!(
                "Opened {}:{}",
                m.rel_path, m.line_1based
            )));
            app.invalidate();
        }
    }
}

unsafe extern "system" fn fif_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut FifDlgState;
    if ptr.is_null() {
        if msg == WM_APP_FIF_DONE && lparam != 0 {
            drop(Box::from_raw(lparam as *mut FifWorkerResult));
            return 0;
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut cr);
            FillRect(hdc, &cr, state.bg_brush);
            EndPaint(hwnd, &ps);
            0
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = wparam as HDC;
            SetTextColor(hdc, state.palette.text_primary);
            SetBkColor(hdc, state.palette.window_bg);
            state.bg_brush as LRESULT
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let hdc = wparam as HDC;
            SetTextColor(hdc, state.palette.text_primary);
            SetBkColor(hdc, state.palette.surface_bg);
            state.surface_brush as LRESULT
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            let notify = ((wparam >> 16) & 0xFFFF) as u16;
            match id {
                IDC_FIF_SEARCH => state.on_search_button(),
                IDC_FIF_OPEN => state.accept_selected(),
                IDC_FIF_CLOSE => {
                    DestroyWindow(hwnd);
                }
                IDC_FIF_LIST if notify == LBN_DBLCLK as u16 => {
                    state.accept_selected();
                }
                _ => {}
            }
            0
        }
        WM_APP_FIF_DONE => {
            if lparam != 0 {
                let res = Box::from_raw(lparam as *mut FifWorkerResult);
                state.finish_search(*res);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            state.cancel_active_search(None);
            state.closed = true;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
