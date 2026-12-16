//! Single-instance Win32 IPC forwarding (`FindWindowW` + `WM_COPYDATA`).
//!
//! Prevents NoteZero from spawning a separate process per file double-click in Explorer:
//! when an existing NoteZero window is already running (and `--new-window` is not set),
//! the newly launched process forwards its absolute file paths via `WM_COPYDATA`, brings
//! the existing window to the foreground, and exits immediately (~3 ms).

use std::path::Path;

use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SendMessageW, SetForegroundWindow, ShowWindow, SW_RESTORE, WM_COPYDATA,
};

use crate::win32::to_wide;

/// Magic `dwData` tag identifying NoteZero UTF-8 newline-delimited file-open payloads.
pub(crate) const NOTEZERO_IPC_OPEN_FILES: usize = 0x4E5A_4F50; // "NZOP"
/// Window class name registered in `app::run` for single-instance discovery.
pub(crate) const MAIN_WINDOW_CLASS: &str = "NoteZeroMainWindow";

fn resolve_abs_path(raw: &str) -> String {
    let p = Path::new(raw);
    if p.is_absolute() {
        return raw.to_owned();
    }
    if let Ok(cwd) = std::env::current_dir() {
        return cwd.join(p).to_string_lossy().into_owned();
    }
    raw.to_owned()
}

/// Checks for an already-running NoteZero window and forwards `files` to it as new tabs.
/// Returns `true` when forwarded (caller should exit immediately with code 0).
pub(crate) fn try_forward_to_existing(files: &[String]) -> bool {
    let cls = to_wide(MAIN_WINDOW_CLASS);
    let existing: HWND = unsafe { FindWindowW(cls.as_ptr(), std::ptr::null()) };
    if existing.is_null() {
        return false;
    }

    let payload: String = files
        .iter()
        .map(|f| resolve_abs_path(f))
        .collect::<Vec<_>>()
        .join("\n");
    let bytes = payload.as_bytes();

    let cds = COPYDATASTRUCT {
        dwData: NOTEZERO_IPC_OPEN_FILES,
        cbData: bytes.len() as u32,
        lpData: if bytes.is_empty() {
            std::ptr::null_mut()
        } else {
            bytes.as_ptr() as *mut core::ffi::c_void
        },
    };

    unsafe {
        if IsIconic(existing) != 0 {
            ShowWindow(existing, SW_RESTORE);
        }
        SetForegroundWindow(existing);
        SendMessageW(
            existing,
            WM_COPYDATA,
            0,
            (&cds as *const COPYDATASTRUCT) as LPARAM,
        );
    }
    true
}

/// Decodes a `WM_COPYDATA` `lparam` carrying NoteZero file-open paths.
/// Returns `Some(paths)` if this message is a valid `NOTEZERO_IPC_OPEN_FILES` payload.
pub(crate) fn decode_copydata_files(lparam: LPARAM) -> Option<Vec<String>> {
    if lparam == 0 {
        return None;
    }
    let cds = unsafe { &*(lparam as *const COPYDATASTRUCT) };
    if cds.dwData != NOTEZERO_IPC_OPEN_FILES {
        return None;
    }
    if cds.cbData == 0 || cds.lpData.is_null() {
        return Some(Vec::new());
    }
    let len = (cds.cbData as usize).min(256 * 1024);
    let slice = unsafe { std::slice::from_raw_parts(cds.lpData as *const u8, len) };
    let text = std::str::from_utf8(slice).ok()?;
    let paths = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    Some(paths)
}
