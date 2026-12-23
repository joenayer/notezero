//! Native Fluent 2 Win32 Find & Replace in Files modal dialog (`Ctrl+Shift+F`).
//! Supports recursive search, async dry-run/confirm Replace in Files, globs, and open-tab priority.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Once};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, UpdateWindow, HBRUSH};
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, IsDialogMessageW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, ES_AUTOHSCROLL,
    GWLP_USERDATA, LBN_DBLCLK, LBS_NOTIFY, LB_GETCURSEL, LB_RESETCONTENT, MSG, SW_SHOW, WM_CLOSE,
    WM_COMMAND, WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT, WS_BORDER, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VSCROLL,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::find_in_files::{FileMatch, FindInFilesOptions};
use notezero::core::replace_in_files::ReplaceInFilesOptions;

use crate::win32::app::AppState;
use crate::win32::find_in_files_worker::{
    build_fif_search_opts, collect_fif_launch_context, compute_fif_window_rect,
    confirm_rif_preview, drain_stale_fif_messages, format_fif_status, format_rif_status,
    make_fif_themed, populate_fif_listbox, populate_rif_listbox, read_ctrl_text,
    register_fif_window_class, reload_clean_tabs_after_replace, set_ctrl_text, spawn_fif_search,
    spawn_rif_worker, FifWorkerResult, RifWorkerResult, WM_APP_FIF_DONE, WM_APP_RIF_DONE,
};
use crate::win32::theme::{apply_dark_titlebar, Palette};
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
const IDC_FIF_REPLACE: usize = 6414;
const IDC_FIF_REPLACE_BTN: usize = 6415;

static REGISTER_FIF_CLASS: Once = Once::new();

struct FifDlgState {
    hwnd: HWND,
    query_hwnd: HWND,
    replace_hwnd: HWND,
    dir_hwnd: HWND,
    include_hwnd: HWND,
    exclude_hwnd: HWND,
    case_hwnd: HWND,
    word_hwnd: HWND,
    regex_hwnd: HWND,
    extended_hwnd: HWND,
    search_btn_hwnd: HWND,
    replace_btn_hwnd: HWND,
    summary_hwnd: HWND,
    list_hwnd: HWND,
    palette: Palette,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
    open_buffers: Arc<[(PathBuf, String)]>,
    dirty_open_paths: Vec<PathBuf>,
    modified_paths: Vec<PathBuf>,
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
        unsafe { EnableWindow(self.replace_btn_hwnd, 1) };
        if let Some(msg) = status {
            set_ctrl_text(self.summary_hwnd, msg);
        }
    }

    fn on_search_button(&mut self) {
        if self.active_cancel.is_some() {
            self.cancel_active_search(Some("Operation cancelled."));
        } else {
            self.start_search();
        }
    }

    fn build_search_opts(&self, query: &str) -> FindInFilesOptions {
        build_fif_search_opts(
            query,
            [self.dir_hwnd, self.include_hwnd, self.exclude_hwnd],
            [
                self.case_hwnd,
                self.word_hwnd,
                self.regex_hwnd,
                self.extended_hwnd,
            ],
        )
    }

    fn start_search(&mut self) {
        self.cancel_active_search(None);
        let query = read_ctrl_text(self.query_hwnd);
        if query.is_empty() {
            self.results.clear();
            unsafe { SendMessageW(self.list_hwnd, LB_RESETCONTENT, 0, 0) };
            set_ctrl_text(self.summary_hwnd, "Enter a search term and press Search.");
            return;
        }
        let opts = self.build_search_opts(&query);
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

    fn start_replace_worker(&mut self, opts: ReplaceInFilesOptions, status: &str) {
        let cancel = Arc::new(AtomicBool::new(false));
        self.active_cancel = Some(Arc::clone(&cancel));
        unsafe { EnableWindow(self.replace_btn_hwnd, 0) };
        set_ctrl_text(self.search_btn_hwnd, "Cancel");
        set_ctrl_text(self.summary_hwnd, status);
        spawn_rif_worker(self.hwnd, self.generation, opts, cancel);
    }

    fn on_replace_button(&mut self) {
        self.cancel_active_search(None);
        let query = read_ctrl_text(self.query_hwnd);
        if query.is_empty() {
            set_ctrl_text(self.summary_hwnd, "Enter a search term before replacing.");
            return;
        }
        let opts = self.build_search_opts(&query);
        let replacement = read_ctrl_text(self.replace_hwnd);
        let mut dry = ReplaceInFilesOptions::new(opts, &replacement);
        dry.dry_run = true;
        dry.skip_dirty_open_paths = self.dirty_open_paths.clone();
        self.start_replace_worker(dry, "Scanning files for replacement… (Cancel or Esc)");
    }

    fn finish_replace(&mut self, res: RifWorkerResult) {
        if self.closed || res.generation != self.generation {
            return;
        }
        self.active_cancel = None;
        set_ctrl_text(self.search_btn_hwnd, "Search");
        unsafe { EnableWindow(self.replace_btn_hwnd, 1) };
        match res.result {
            Err(err) => {
                let mut msg = String::with_capacity(15 + err.len());
                msg.push_str("Replace error: ");
                msg.push_str(&err);
                set_ctrl_text(self.summary_hwnd, &msg);
            }
            Ok(summary) if summary.cancelled => {
                set_ctrl_text(self.summary_hwnd, "Replace in Files cancelled.");
            }
            Ok(summary) if res.dry_run => {
                if summary.total_replacements == 0 {
                    self.results.clear();
                    unsafe { populate_rif_listbox(self.list_hwnd, &summary) };
                    set_ctrl_text(self.summary_hwnd, "No matches to replace (0 files).");
                } else if unsafe { confirm_rif_preview(self.hwnd, &res.opts.search.root, &summary) }
                {
                    self.generation = self.generation.wrapping_add(1);
                    let mut live = res.opts;
                    live.dry_run = false;
                    self.start_replace_worker(live, "Replacing across files… (Cancel or Esc)");
                } else {
                    set_ctrl_text(self.summary_hwnd, "Replace in Files cancelled.");
                }
            }
            Ok(summary) => {
                self.results.clear();
                for o in &summary.outcomes {
                    if o.written && !self.modified_paths.contains(&o.path) {
                        self.modified_paths.push(o.path.clone());
                    }
                }
                unsafe { populate_rif_listbox(self.list_hwnd, &summary) };
                set_ctrl_text(self.summary_hwnd, &format_rif_status(&summary));
            }
        }
    }

    fn finish_search(&mut self, res: FifWorkerResult) {
        if self.closed || res.generation != self.generation || res.summary.cancelled {
            return;
        }
        self.active_cancel = None;
        set_ctrl_text(self.search_btn_hwnd, "Search");
        let status = format_fif_status(&res.summary);
        self.results = res.summary.matches;
        unsafe { populate_fif_listbox(self.list_hwnd, &self.results) };
        set_ctrl_text(self.summary_hwnd, &status);
    }

    fn accept_selected(&mut self) {
        let sel = unsafe { SendMessageW(self.list_hwnd, LB_GETCURSEL, 0, 0) };
        if sel >= 0 {
            if let Some(m) = self.results.get(sel as usize) {
                self.chosen = Some(m.clone());
                unsafe { DestroyWindow(self.hwnd) };
            }
        }
    }
}

/// Opens the Find in Files dialog (`Ctrl+Shift+F`) and opens the chosen `file:line:col` in a tab.
pub(crate) fn show_find_in_files_dialog(app: &mut AppState) {
    app.sync_from_editor();
    let (default_dir, open_buffers, dirty_open_paths) = collect_fif_launch_context(app);
    let (hinst, owner, dpi) = (app.hinst, app.hwnd, app.window_dpi());
    let cls = to_wide("NoteZeroFindInFiles");
    REGISTER_FIF_CLASS.call_once(|| unsafe {
        register_fif_window_class(hinst, &cls, Some(fif_wnd_proc));
    });

    let (cw, ch) = (scale_dp(680, dpi), scale_dp(506, dpi));
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let (wx, wy, ww, wh) = unsafe { compute_fif_window_rect(owner, cw, ch, style, dpi) };
    let null = std::ptr::null_mut();

    let mut dlg = Box::new(FifDlgState {
        hwnd: null,
        query_hwnd: null,
        replace_hwnd: null,
        dir_hwnd: null,
        include_hwnd: null,
        exclude_hwnd: null,
        case_hwnd: null,
        word_hwnd: null,
        regex_hwnd: null,
        extended_hwnd: null,
        search_btn_hwnd: null,
        replace_btn_hwnd: null,
        summary_hwnd: null,
        list_hwnd: null,
        palette: app.palette,
        bg_brush: unsafe { CreateSolidBrush(app.palette.window_bg) },
        surface_brush: unsafe { CreateSolidBrush(app.palette.surface_bg) },
        open_buffers,
        dirty_open_paths,
        modified_paths: Vec::new(),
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
            null,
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

    let (font, pad, lbl_w) = (app.ui_fonts.ui, scale_dp(12, dpi), scale_dp(76, dpi));
    let (edit_h, row_gap) = (scale_dp(24, dpi), scale_dp(30, dpi));
    let (lbl_dy, btn_dy) = (scale_dp(3, dpi), scale_dp(2, dpi));
    let full_w = cw - pad * 2 - lbl_w;
    let dark = app.palette.dark;
    let mk = |c: &str, t: &str, st: u32, r: [i32; 4], id: usize| unsafe {
        make_fif_themed(c, t, st, r, (hwnd, id, hinst, font, dark))
    };
    let edit_st = WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32;
    let row_edit = |x: i32, y: i32, w: i32, lbl: &str, val: &str, id: usize| {
        mk("STATIC", lbl, 0, [x, y + lbl_dy, lbl_w, edit_h], 0);
        mk("EDIT", val, edit_st, [x + lbl_w, y, w, edit_h], id)
    };

    dlg.query_hwnd = row_edit(pad, pad, full_w, "Find what:", "", IDC_FIF_QUERY);
    dlg.replace_hwnd = row_edit(pad, pad + row_gap, full_w, "Replace:", "", IDC_FIF_REPLACE);
    dlg.dir_hwnd = row_edit(
        pad,
        pad + row_gap * 2,
        full_w,
        "Folder:",
        &default_dir,
        IDC_FIF_DIR,
    );
    let y2 = pad + row_gap * 3;
    let half_w = (full_w - lbl_w - pad) / 2;
    dlg.include_hwnd = row_edit(
        pad,
        y2,
        half_w,
        "Include:",
        "*.rs, *.md, *.txt",
        IDC_FIF_INCLUDE,
    );
    let x_exc = pad + lbl_w + half_w + pad;
    let exc_w = cw - pad - (x_exc + lbl_w);
    dlg.exclude_hwnd = row_edit(x_exc, y2, exc_w, "Exclude:", "", IDC_FIF_EXCLUDE);

    let y3 = y2 + row_gap;
    let (cw4, chk_st) = (scale_dp(102, dpi), WS_TABSTOP | BS_AUTOCHECKBOX as u32);
    dlg.case_hwnd = mk(
        "BUTTON",
        "Match case",
        chk_st,
        [pad, y3, cw4, edit_h],
        IDC_FIF_CASE,
    );
    dlg.word_hwnd = mk(
        "BUTTON",
        "Whole word",
        chk_st,
        [pad + cw4, y3, cw4, edit_h],
        IDC_FIF_WORD,
    );
    dlg.regex_hwnd = mk(
        "BUTTON",
        "Regex (.*)",
        chk_st,
        [pad + cw4 * 2, y3, cw4, edit_h],
        IDC_FIF_REGEX,
    );
    let ext_r = [pad + cw4 * 3, y3, cw4 + scale_dp(12, dpi), edit_h];
    dlg.extended_hwnd = mk("BUTTON", "Extended (\\n)", chk_st, ext_r, IDC_FIF_EXTENDED);
    let btn_w = scale_dp(96, dpi);
    let srch_r = [cw - pad - btn_w, y3 - btn_dy, btn_w, edit_h + btn_dy];
    dlg.search_btn_hwnd = mk(
        "BUTTON",
        "Search",
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        srch_r,
        IDC_FIF_SEARCH,
    );

    let y4 = y3 + row_gap;
    let sum_r = [pad, y4, cw - pad * 2, scale_dp(20, dpi)];
    dlg.summary_hwnd = mk(
        "STATIC",
        "Enter a search term and press Search (or Enter).",
        0,
        sum_r,
        IDC_FIF_SUMMARY,
    );

    let (y5, btn_h) = (y4 + scale_dp(24, dpi), scale_dp(28, dpi));
    let list_h = (ch - y5 - btn_h - pad * 2).max(scale_dp(120, dpi));
    let lst_st = WS_BORDER | WS_VSCROLL | WS_TABSTOP | LBS_NOTIFY as u32;
    dlg.list_hwnd = mk(
        "LISTBOX",
        "",
        lst_st,
        [pad, y5, cw - pad * 2, list_h],
        IDC_FIF_LIST,
    );

    let (y_btn, push_st) = (ch - pad - btn_h, WS_TABSTOP | BS_PUSHBUTTON as u32);
    let rep_r = [pad, y_btn, scale_dp(124, dpi), btn_h];
    let opn_r = [
        cw - pad - btn_w * 2 - pad,
        y_btn,
        btn_w + scale_dp(10, dpi),
        btn_h,
    ];
    dlg.replace_btn_hwnd = mk(
        "BUTTON",
        "Replace in Files",
        push_st,
        rep_r,
        IDC_FIF_REPLACE_BTN,
    );
    mk("BUTTON", "Open Selected", push_st, opn_r, IDC_FIF_OPEN);
    mk(
        "BUTTON",
        "Close",
        push_st,
        [cw - pad - btn_w, y_btn, btn_w, btn_h],
        IDC_FIF_CLOSE,
    );

    let dlg_ptr = Box::into_raw(dlg);
    app.parity.modal_open = true;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, dlg_ptr as isize);
        EnableWindow(owner, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetFocus((*dlg_ptr).query_hwnd);
        SendMessageW((*dlg_ptr).query_hwnd, EM_SETSEL, 0, -1);

        let mut msg: MSG = std::mem::zeroed();
        while !(*dlg_ptr).closed && GetMessageW(&mut msg, null, 0, 0) > 0 {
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
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        drain_stale_fif_messages();
        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
        let final_dlg = Box::from_raw(dlg_ptr);
        DeleteObject(final_dlg.bg_brush);
        DeleteObject(final_dlg.surface_brush);
        app.parity.modal_open = false;

        reload_clean_tabs_after_replace(app, &final_dlg.modified_paths);
        if let Some(m) = final_dlg.chosen {
            let path_str = m.path.to_string_lossy().into_owned();
            app.open_file(&path_str, None);
            app.jump_to_source_line(m.line_1based);
            app.notify_owned(format!("Opened {}:{}", m.rel_path, m.line_1based), false);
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
        if lparam != 0 && msg == WM_APP_FIF_DONE {
            drop(Box::from_raw(lparam as *mut FifWorkerResult));
            return 0;
        }
        if lparam != 0 && msg == WM_APP_RIF_DONE {
            drop(Box::from_raw(lparam as *mut RifWorkerResult));
            return 0;
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => crate::win32::fluent_draw::paint_solid_bg(hwnd, state.bg_brush),
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => crate::win32::fluent_draw::ctl_color(
            wparam,
            state.palette.text_primary,
            state.palette.window_bg,
            state.bg_brush,
        ),
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => crate::win32::fluent_draw::ctl_color(
            wparam,
            state.palette.text_primary,
            state.palette.surface_bg,
            state.surface_brush,
        ),
        WM_COMMAND => {
            let (id, notify) = (wparam & 0xFFFF, ((wparam >> 16) & 0xFFFF) as u16);
            match id {
                IDC_FIF_SEARCH => state.on_search_button(),
                IDC_FIF_REPLACE_BTN => state.on_replace_button(),
                IDC_FIF_OPEN => state.accept_selected(),
                IDC_FIF_CLOSE => {
                    DestroyWindow(hwnd);
                }
                IDC_FIF_LIST if notify == LBN_DBLCLK as u16 => state.accept_selected(),
                _ => {}
            }
            0
        }
        WM_APP_FIF_DONE => {
            if lparam != 0 {
                state.finish_search(*Box::from_raw(lparam as *mut FifWorkerResult));
            }
            0
        }
        WM_APP_RIF_DONE => {
            if lparam != 0 {
                state.finish_replace(*Box::from_raw(lparam as *mut RifWorkerResult));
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
