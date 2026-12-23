//! Off-UI-thread background workers for Win32 Find & Replace in Files (`Ctrl+Shift+F`).
//!
//! Runs `search_directory_cancellable` and `replace_in_directory_cancellable` on detached
//! worker threads and posts `WM_APP_FIF_DONE` / `WM_APP_RIF_DONE` back to the dialog HWND.
//! Stale generations, cancellations, and post-destroy races are freed cleanly without
//! leaking memory or blocking the dialog message pump.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, LoadCursorW, MessageBoxW, PeekMessageW, PostMessageW,
    RegisterClassExW, SendMessageW, SetWindowTextW, CS_HREDRAW, CS_VREDRAW, IDC_ARROW, IDYES,
    LB_ADDSTRING, LB_RESETCONTENT, LB_SETCURSEL, MB_ICONWARNING, MB_YESNO, MSG, PM_REMOVE, WM_APP,
    WM_SETREDRAW, WNDCLASSEXW, WNDPROC,
};

use crate::win32::app::AppState;
use crate::win32::theme::apply_control_theme;
use crate::win32::{from_wide, to_wide};
use notezero::core::encoding::decode_bytes;
use notezero::core::find_in_files::{
    canonical_key, search_directory_cancellable, FileMatch, FindInFilesOptions, FindInFilesSummary,
};
use notezero::core::replace_in_files::{
    replace_in_directory_cancellable, ReplaceInFilesOptions, ReplaceInFilesSummary,
};

const BM_GETCHECK: u32 = 0x00F0;

pub(crate) fn read_ctrl_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        if len > 0 {
            GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        }
        from_wide(&buf)
    }
}

pub(crate) fn is_ctrl_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) != 0 }
}

pub(crate) fn set_ctrl_text(hwnd: HWND, text: &str) {
    let w = to_wide(text);
    unsafe {
        SetWindowTextW(hwnd, w.as_ptr());
    }
}

/// Custom Win32 message posted when a background Find in Files scan finishes.
pub(crate) const WM_APP_FIF_DONE: u32 = WM_APP + 43;

/// Custom Win32 message posted when a background Replace in Files scan/write finishes.
pub(crate) const WM_APP_RIF_DONE: u32 = WM_APP + 44;

/// Result payload transferred from the background search thread to the dialog proc.
pub(crate) struct FifWorkerResult {
    pub(crate) generation: u64,
    pub(crate) summary: FindInFilesSummary,
}

/// Result payload transferred from the background replace thread to the dialog proc.
pub(crate) struct RifWorkerResult {
    pub(crate) generation: u64,
    pub(crate) dry_run: bool,
    pub(crate) opts: ReplaceInFilesOptions,
    pub(crate) result: Result<ReplaceInFilesSummary, String>,
}

#[inline(never)]
fn spawn_worker_msg(
    hwnd: HWND,
    msg: u32,
    work: Box<dyn FnOnce() -> LPARAM + Send>,
    drop_payload: fn(LPARAM),
) {
    let hwnd_raw = hwnd as usize;
    let _ = std::thread::spawn(move || {
        let payload = work();
        let posted = unsafe { PostMessageW(hwnd_raw as HWND, msg, 0, payload) };
        if posted == 0 {
            drop_payload(payload);
        }
    });
}

fn drop_fif_payload(p: LPARAM) {
    if p != 0 {
        unsafe { drop(Box::from_raw(p as *mut FifWorkerResult)) };
    }
}

fn drop_rif_payload(p: LPARAM) {
    if p != 0 {
        unsafe { drop(Box::from_raw(p as *mut RifWorkerResult)) };
    }
}

/// Spawns a background thread to execute `search_directory_cancellable` and post
/// `WM_APP_FIF_DONE` to `hwnd`.
pub(crate) fn spawn_fif_search(
    hwnd: HWND,
    generation: u64,
    opts: FindInFilesOptions,
    open_buffers: Arc<[(PathBuf, String)]>,
    cancel: Arc<AtomicBool>,
) {
    spawn_worker_msg(
        hwnd,
        WM_APP_FIF_DONE,
        Box::new(move || {
            let summary = search_directory_cancellable(&opts, &open_buffers, &cancel);
            Box::into_raw(Box::new(FifWorkerResult {
                generation,
                summary,
            })) as LPARAM
        }),
        drop_fif_payload,
    );
}

/// Spawns a background thread to execute `replace_in_directory_cancellable` and post
/// `WM_APP_RIF_DONE` to `hwnd`.
pub(crate) fn spawn_rif_worker(
    hwnd: HWND,
    generation: u64,
    opts: ReplaceInFilesOptions,
    cancel: Arc<AtomicBool>,
) {
    spawn_worker_msg(
        hwnd,
        WM_APP_RIF_DONE,
        Box::new(move || {
            let dry_run = opts.dry_run;
            let result = replace_in_directory_cancellable(&opts, &cancel);
            Box::into_raw(Box::new(RifWorkerResult {
                generation,
                dry_run,
                opts,
                result,
            })) as LPARAM
        }),
        drop_rif_payload,
    );
}

/// Drains any queued `WM_APP_FIF_DONE` and `WM_APP_RIF_DONE` messages on the calling thread
/// after the dialog window is destroyed so boxed worker results are never leaked.
pub(crate) unsafe fn drain_stale_fif_messages() {
    let mut msg: MSG = std::mem::zeroed();
    while PeekMessageW(
        &mut msg,
        std::ptr::null_mut(),
        WM_APP_FIF_DONE,
        WM_APP_FIF_DONE,
        PM_REMOVE,
    ) != 0
    {
        if msg.lParam != 0 {
            drop(Box::from_raw(msg.lParam as *mut FifWorkerResult));
        }
    }
    while PeekMessageW(
        &mut msg,
        std::ptr::null_mut(),
        WM_APP_RIF_DONE,
        WM_APP_RIF_DONE,
        PM_REMOVE,
    ) != 0
    {
        if msg.lParam != 0 {
            drop(Box::from_raw(msg.lParam as *mut RifWorkerResult));
        }
    }
}

/// Formats the status summary line for a completed Find in Files scan.
pub(crate) fn format_fif_status(summary: &FindInFilesSummary) -> String {
    let mut out = String::with_capacity(64);
    let _ = write!(
        out,
        "{} matches in {} files ({} searched, {} binary skipped{})",
        summary.matches.len(),
        summary.files_matched,
        summary.files_searched,
        summary.files_skipped_binary,
        if summary.truncated { ", truncated" } else { "" }
    );
    out
}

/// Registers the Win32 window class for the Find in Files dialog.
pub(crate) unsafe fn register_fif_window_class(
    hinst: windows_sys::Win32::Foundation::HINSTANCE,
    cls: &[u16],
    wnd_proc: WNDPROC,
) {
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: wnd_proc,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: std::ptr::null_mut(),
        hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: std::ptr::null_mut(),
    };
    RegisterClassExW(&wc);
}

#[inline(never)]
unsafe fn populate_listbox(
    list_hwnd: HWND,
    count: usize,
    fmt_row: &mut dyn FnMut(usize, &mut String),
) {
    SendMessageW(list_hwnd, WM_SETREDRAW, 0, 0);
    SendMessageW(list_hwnd, LB_RESETCONTENT, 0, 0);
    let mut row = String::with_capacity(128);
    for idx in 0..count {
        row.clear();
        fmt_row(idx, &mut row);
        let w = to_wide(&row);
        SendMessageW(list_hwnd, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    if count > 0 {
        SendMessageW(list_hwnd, LB_SETCURSEL, 0, 0);
    }
    SendMessageW(list_hwnd, WM_SETREDRAW, 1, 0);
    InvalidateRect(list_hwnd, std::ptr::null(), 1);
}

/// Populates the results listbox in a single flicker-free batch.
pub(crate) unsafe fn populate_fif_listbox(list_hwnd: HWND, results: &[FileMatch]) {
    populate_listbox(list_hwnd, results.len(), &mut |idx, row| {
        let m = &results[idx];
        let _ = write!(
            row,
            "{}:{}:{}  {}",
            m.rel_path,
            m.line_1based,
            m.col_1based,
            m.line_text.trim()
        );
    });
}

/// Prompts the user to confirm writing a previewed Replace in Files batch to disk.
pub(crate) unsafe fn confirm_rif_preview(
    hwnd: HWND,
    root: &Path,
    preview: &ReplaceInFilesSummary,
) -> bool {
    let mut prompt = String::with_capacity(160);
    let _ = write!(
        prompt,
        "Replace {} occurrence(s) across {} file(s) in:\n{}",
        preview.total_replacements,
        preview.files_modified,
        root.display()
    );
    if preview.files_skipped_dirty > 0 {
        let _ = write!(
            prompt,
            "\n({} unsaved open tab(s) will be skipped)",
            preview.files_skipped_dirty
        );
    }
    prompt.push_str("\n\nThis writes directly to disk. Continue?");
    let w_prompt = to_wide(&prompt);
    let w_title = to_wide("Replace in Files — NoteZero");
    MessageBoxW(
        hwnd,
        w_prompt.as_ptr(),
        w_title.as_ptr(),
        MB_YESNO | MB_ICONWARNING,
    ) == IDYES
}

/// Formats the status summary line for a completed Replace in Files operation.
pub(crate) fn format_rif_status(summary: &ReplaceInFilesSummary) -> String {
    let mut out = String::with_capacity(80);
    let _ = write!(
        out,
        "Replaced {} occurrence(s) in {} file(s) ({} scanned",
        summary.total_replacements, summary.files_modified, summary.files_scanned
    );
    if summary.files_skipped_dirty > 0 {
        let _ = write!(out, ", {} unsaved skipped", summary.files_skipped_dirty);
    }
    if summary.files_errored > 0 {
        let _ = write!(out, ", {} errors", summary.files_errored);
    }
    out.push(')');
    out
}

/// Populates the results listbox with per-file Replace in Files outcomes.
pub(crate) unsafe fn populate_rif_listbox(list_hwnd: HWND, summary: &ReplaceInFilesSummary) {
    populate_listbox(list_hwnd, summary.outcomes.len(), &mut |idx, row| {
        let o = &summary.outcomes[idx];
        let _ = write!(
            row,
            "{}  ({} replacement{})",
            o.rel_path,
            o.replacements,
            if o.replacements == 1 { "" } else { "s" }
        );
    });
}

#[inline(never)]
pub(crate) unsafe fn make_fif_themed(
    class: &str,
    text: &str,
    st: u32,
    xywh: [i32; 4],
    ctx: (
        HWND,
        usize,
        windows_sys::Win32::Foundation::HINSTANCE,
        windows_sys::Win32::Graphics::Gdi::HFONT,
        bool,
    ),
) -> HWND {
    let child = crate::win32::fluent_draw::create_child_control(
        (class, text),
        windows_sys::Win32::UI::WindowsAndMessaging::WS_CHILD
            | windows_sys::Win32::UI::WindowsAndMessaging::WS_VISIBLE
            | st,
        xywh,
        ctx.0,
        ctx.1,
        ctx.2,
        ctx.3,
    );
    apply_control_theme(child, ctx.4);
    child
}

/// Reloads any clean open tabs whose backing files were modified on disk by Replace in Files.
pub(crate) fn reload_clean_tabs_after_replace(app: &mut AppState, modified: &[PathBuf]) {
    if modified.is_empty() {
        return;
    }
    let parse_now = app.settings.reader_mode != notezero::core::settings::ReaderMode::Source;
    let mod_keys: Vec<String> = modified.iter().map(|p| canonical_key(p)).collect();
    let mut active_reloaded = false;
    for (idx, tab) in app.tabs.iter_mut().enumerate() {
        if tab.dirty || tab.editor_dirty {
            continue;
        }
        let Some(ref p) = tab.path else {
            continue;
        };
        let tab_path = Path::new(p);
        let tab_key = canonical_key(tab_path);
        if !mod_keys.contains(&tab_key) {
            continue;
        }
        let Ok(bytes) = std::fs::read(tab_path) else {
            continue;
        };
        let decoded = decode_bytes(&bytes);
        tab.text = decoded.text;
        tab.encoding = decoded.encoding;
        tab.line_ending = decoded.line_ending;
        tab.undo.reset(tab.text.clone());
        tab.fold.unfold_all();
        tab.dirty = false;
        tab.editor_dirty = false;
        tab.file_stamp = notezero::core::file_watch::FileStamp::read_from_path(p);
        tab.conflict_notified_stamp = None;
        tab.missing_notified = false;
        let mut pos = tab.cursor_byte.min(tab.text.len());
        while pos > 0 && !tab.text.is_char_boundary(pos) {
            pos -= 1;
        }
        tab.cursor_byte = pos;
        tab.reparse(parse_now);
        if idx == app.active {
            active_reloaded = true;
        }
    }
    if active_reloaded {
        app.load_active_tab_into_editor();
        app.invalidate();
    }
}

/// Computes the centered outer window `(x, y, w, h)` for a client size `(cw, ch)` at `dpi`.
pub(crate) unsafe fn compute_fif_window_rect(
    owner: HWND,
    cw: i32,
    ch: i32,
    style: u32,
    dpi: u32,
) -> (i32, i32, i32, i32) {
    let mut wr = windows_sys::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: cw,
        bottom: ch,
    };
    windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut wr, style, 0, 0, dpi);
    let ww = wr.right - wr.left;
    let wh = wr.bottom - wr.top;
    let mut or = windows_sys::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 800,
        bottom: 600,
    };
    windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect(owner, &mut or);
    (
        or.left + ((or.right - or.left) - ww) / 2,
        or.top + ((or.bottom - or.top) - wh) / 2,
        ww,
        wh,
    )
}

pub(crate) type OpenBufferList = Arc<[(PathBuf, String)]>;

/// Collects `(default_dir, open_buffers, dirty_open_paths)` for launching Find & Replace in Files.
pub(crate) fn collect_fif_launch_context(app: &AppState) -> (String, OpenBufferList, Vec<PathBuf>) {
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
    let dirty_open_paths: Vec<PathBuf> = app
        .tabs
        .iter()
        .filter(|t| t.dirty || t.editor_dirty)
        .filter_map(|t| t.path.as_ref().map(PathBuf::from))
        .collect();
    (default_dir, Arc::from(open_buffers), dirty_open_paths)
}

/// Builds `FindInFilesOptions` from the Win32 dialog edit `[dir, include, exclude]` and
/// checkbox `[case, word, regex, extended]` control handles.
pub(crate) fn build_fif_search_opts(
    query: &str,
    edits: [HWND; 3],
    checks: [HWND; 4],
) -> FindInFilesOptions {
    let dir = read_ctrl_text(edits[0]);
    let mut opts = FindInFilesOptions::new(PathBuf::from(dir.trim()), query);
    opts.include_globs = read_ctrl_text(edits[1]);
    opts.exclude_globs = read_ctrl_text(edits[2]);
    opts.search_opts.case_sensitive = is_ctrl_checked(checks[0]);
    opts.search_opts.whole_word = is_ctrl_checked(checks[1]);
    opts.mode = if is_ctrl_checked(checks[2]) {
        notezero::core::search::SearchMode::Regex
    } else if is_ctrl_checked(checks[3]) {
        notezero::core::search::SearchMode::Extended
    } else {
        notezero::core::search::SearchMode::Normal
    };
    opts
}
