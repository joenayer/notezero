//! Off-UI-thread background worker for Win32 Find in Files (`Ctrl+Shift+F`).
//!
//! Runs `search_directory_cancellable` on a detached worker thread and posts
//! `WM_APP_FIF_DONE` back to the dialog HWND with a boxed `FifWorkerResult`.
//! Stale generations, cancellations, and post-destroy races are freed cleanly
//! without leaking memory or blocking the dialog message pump.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, LoadCursorW, PeekMessageW, PostMessageW,
    RegisterClassExW, SendMessageW, SetWindowTextW, CS_HREDRAW, CS_VREDRAW, IDC_ARROW,
    LB_ADDSTRING, LB_RESETCONTENT, LB_SETCURSEL, MSG, PM_REMOVE, WM_APP, WM_SETREDRAW, WNDCLASSEXW,
    WNDPROC,
};

use crate::win32::{from_wide, to_wide};
use notezero::core::find_in_files::{
    search_directory_cancellable, FileMatch, FindInFilesOptions, FindInFilesSummary,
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

/// Result payload transferred from the background search thread to the dialog proc.
pub(crate) struct FifWorkerResult {
    pub(crate) generation: u64,
    pub(crate) summary: FindInFilesSummary,
}

/// Spawns a background thread to execute `search_directory_cancellable` and post
/// `WM_APP_FIF_DONE` to `hwnd`. If `PostMessageW` fails (for example, the dialog
/// was already destroyed), the boxed payload is immediately dropped.
pub(crate) fn spawn_fif_search(
    hwnd: HWND,
    generation: u64,
    opts: FindInFilesOptions,
    open_buffers: Arc<[(PathBuf, String)]>,
    cancel: Arc<AtomicBool>,
) {
    let hwnd_raw = hwnd as usize;
    let _ = std::thread::Builder::new()
        .name("nz-fif-worker".to_owned())
        .spawn(move || {
            let summary = search_directory_cancellable(&opts, &open_buffers, &cancel);
            let payload = Box::into_raw(Box::new(FifWorkerResult {
                generation,
                summary,
            }));
            let posted =
                unsafe { PostMessageW(hwnd_raw as HWND, WM_APP_FIF_DONE, 0, payload as LPARAM) };
            if posted == 0 {
                unsafe {
                    drop(Box::from_raw(payload));
                }
            }
        });
}

/// Drains any queued `WM_APP_FIF_DONE` messages on the calling thread after the
/// dialog window is destroyed so boxed worker results are never leaked.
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
}

/// Formats the status summary line for a completed Find in Files scan.
pub(crate) fn format_fif_status(summary: &FindInFilesSummary) -> String {
    format!(
        "{} matches in {} files ({} searched, {} binary skipped{})",
        summary.matches.len(),
        summary.files_matched,
        summary.files_searched,
        summary.files_skipped_binary,
        if summary.truncated { ", truncated" } else { "" }
    )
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

/// Populates the results listbox in a single flicker-free batch.
pub(crate) unsafe fn populate_fif_listbox(list_hwnd: HWND, results: &[FileMatch]) {
    SendMessageW(list_hwnd, WM_SETREDRAW, 0, 0);
    SendMessageW(list_hwnd, LB_RESETCONTENT, 0, 0);
    for m in results {
        let row = format!(
            "{}:{}:{}  {}",
            m.rel_path,
            m.line_1based,
            m.col_1based,
            m.line_text.trim()
        );
        let w = to_wide(&row);
        SendMessageW(list_hwnd, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
    if !results.is_empty() {
        SendMessageW(list_hwnd, LB_SETCURSEL, 0, 0);
    }
    SendMessageW(list_hwnd, WM_SETREDRAW, 1, 0);
    InvalidateRect(list_hwnd, std::ptr::null(), 1);
}
