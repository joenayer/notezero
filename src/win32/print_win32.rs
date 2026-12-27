//! Win32 Print / Save as PDF (`Ctrl+P`) via zero-CDN `@media print` HTML + `ShellExecuteW`.
//!
//! Uses exclusive `create_new(true)` temporary files inside `%LOCALAPPDATA%\NoteZero\print_tmp`
//! (Rule 14) and prunes older print HTML artifacts beyond the 4 most recent files.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

use notezero::core::reader_html::export_print_html;

use crate::win32::app::AppState;
use crate::win32::dialogs::show_info;
use crate::win32::to_wide;

static PRINT_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn private_print_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let mut p = PathBuf::from(local);
        p.push("NoteZero");
        p.push("print_tmp");
        if std::fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    let mut p = std::env::temp_dir();
    p.push("NoteZeroPrint");
    let _ = std::fs::create_dir_all(&p);
    p
}

fn cleanup_stale_print_files(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with("nz_print_") && name.ends_with(".html") {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            files.push((mtime, path));
        }
    }
    notezero::core::compact_sort_by(&mut files, |a, b| b.0.cmp(&a.0));
    for (_, old_path) in files.into_iter().skip(4) {
        let _ = std::fs::remove_file(old_path);
    }
}

/// Exports the active tab to an exclusive (`create_new(true)`), uniquely named print-styled
/// zero-CDN HTML file inside `%LOCALAPPDATA%\NoteZero\print_tmp` and opens it in the system
/// browser to trigger the Print / Save as PDF dialog (`Ctrl+P`).
pub(crate) fn print_active_tab(state: &mut AppState) {
    state.sync_from_editor();
    let title = state.tab().title.clone();
    let raw_text = state.tab().text.clone();
    let html = {
        let doc = state.tab_mut().ensure_doc();
        export_print_html(doc, &title, &raw_text)
    };
    let dir = private_print_dir();
    cleanup_stale_print_files(&dir);
    let pid = std::process::id();
    let mut created: Option<(PathBuf, std::fs::File)> = None;
    for _ in 0..16 {
        let seq = PRINT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = dir.join(format!("nz_print_{pid}_{seq}.html"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                state.parity.modal_open = true;
                show_info(
                    state.hwnd,
                    "Print Failed",
                    &format!("Could not create print file: {e}"),
                );
                state.parity.modal_open = false;
                return;
            }
        }
    }
    let Some((out_path, mut file)) = created else {
        state.notify_str("Could not allocate print file", true);
        return;
    };
    if let Err(err) = file
        .write_all(html.as_bytes())
        .and_then(|()| file.sync_all())
    {
        drop(file);
        let _ = std::fs::remove_file(&out_path);
        state.parity.modal_open = true;
        show_info(
            state.hwnd,
            "Print Failed",
            &format!("Could not write print file: {err}"),
        );
        state.parity.modal_open = false;
        return;
    }
    drop(file);
    let Some(path_str) = out_path.to_str() else {
        state.notify_str("Could not resolve print path", true);
        return;
    };
    let verb = to_wide("open");
    let target = to_wide(path_str);
    unsafe {
        ShellExecuteW(
            state.hwnd,
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOW,
        );
    }
    state.notify_str("Opened Print / Save as PDF", false);
}
