//! Native Win32 dialogs (Open/Save, Font, Save Changes, About, Outline), crash-safe
//! atomic file save (`CreateFileW` + `FlushFileBuffers` + `MoveFileExW`), `.LOG` timestamp,
//! and `%APPDATA%\NoteZero\notezero.ini` persistence.

use std::io::Write;
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, SYSTEMTIME};
use windows_sys::Win32::Graphics::Gdi::LOGFONTW;
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Controls::Dialogs::{
    ChooseFontW, GetOpenFileNameW, GetSaveFileNameW, CF_INITTOLOGFONTSTRUCT, CF_SCREENFONTS,
    CHOOSEFONTW, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Controls::{
    TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_UPDATETIPTEXTW, TTTOOLINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, MessageBoxW, SendMessageW, IDNO, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION,
    MB_OK, MB_YESNOCANCEL, WS_POPUP,
};

use crate::win32::{from_wide, to_wide};
use notezero::core::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    Save,
    DontSave,
    Cancel,
}

/// Shows the Windows 11 Notepad "Do you want to save changes?" prompt.
pub fn prompt_save_changes(hwnd: HWND, doc_title: &str) -> SaveChoice {
    let title = to_wide("NoteZero");
    let msg = to_wide(&format!("Do you want to save changes to {doc_title}?"));
    let res = unsafe {
        MessageBoxW(
            hwnd,
            msg.as_ptr(),
            title.as_ptr(),
            MB_YESNOCANCEL | MB_ICONQUESTION,
        )
    };
    match res {
        IDYES => SaveChoice::Save,
        IDNO => SaveChoice::DontSave,
        _ => SaveChoice::Cancel,
    }
}

/// Displays an informational dialog box.
pub fn show_info(hwnd: HWND, title: &str, message: &str) {
    let t = to_wide(title);
    let m = to_wide(message);
    unsafe {
        MessageBoxW(hwnd, m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
}

/// Opens the native Win32 File Open dialog.
pub fn open_file_dialog(hwnd: HWND) -> Option<String> {
    let mut file_buf = vec![0u16; 4096];
    let filter: Vec<u16> = "All Supported\0*.txt;*.md;*.markdown;*.json;*.jsonl;*.csv;*.tsv;*.log;*.diff;*.patch;*.yaml;*.yml;*.toml\0Text Documents (*.txt)\0*.txt\0Markdown (*.md)\0*.md;*.markdown\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok != 0 {
        Some(from_wide(&file_buf))
    } else {
        None
    }
}

/// Opens the native Win32 File Save As dialog.
pub fn save_file_dialog(hwnd: HWND, default_name: &str, html_only: bool) -> Option<String> {
    let mut file_buf = vec![0u16; 4096];
    let init = to_wide(default_name);
    let copy_len = init.len().min(file_buf.len() - 1);
    file_buf[..copy_len].copy_from_slice(&init[..copy_len]);

    let filter: Vec<u16> = if html_only {
        "HTML Document (*.html)\0*.html\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect()
    } else {
        "Text Documents (*.txt)\0*.txt\0Markdown (*.md)\0*.md\0All Files (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect()
    };
    let def_ext = to_wide(if html_only { "html" } else { "txt" });

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrDefExt = def_ext.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST;

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok != 0 {
        Some(from_wide(&file_buf))
    } else {
        None
    }
}

/// Opens the native Win32 Font chooser dialog and returns `(font_name, point_size)`.
pub fn choose_font_dialog(
    hwnd: HWND,
    current_name: &str,
    current_pt: i32,
    dpi: u32,
) -> Option<(String, i32)> {
    let eff_dpi = if dpi == 0 { 96 } else { dpi } as i32;
    let mut lf: LOGFONTW = unsafe { std::mem::zeroed() };
    lf.lfHeight = -((current_pt.clamp(8, 72) * eff_dpi) / 72);
    lf.lfWeight = 400;
    let face = to_wide(current_name);
    let copy_len = face.len().min(lf.lfFaceName.len());
    lf.lfFaceName[..copy_len].copy_from_slice(&face[..copy_len]);

    let mut cf: CHOOSEFONTW = unsafe { std::mem::zeroed() };
    cf.lStructSize = std::mem::size_of::<CHOOSEFONTW>() as u32;
    cf.hwndOwner = hwnd;
    cf.lpLogFont = &mut lf;
    cf.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT;

    let ok = unsafe { ChooseFontW(&mut cf) };
    if ok != 0 {
        let name = from_wide(&lf.lfFaceName);
        let pt = (cf.iPointSize / 10).clamp(8, 72);
        Some((name, pt))
    } else {
        None
    }
}

/// Crash-safe atomic file write: writes to a sibling `.notezero.tmp` file,
/// flushes buffers with `sync_all()`, and atomically replaces the target with `MoveFileExW`.
pub fn atomic_write_file(path: &str, data: &[u8]) -> Result<(), String> {
    let tmp_path = format!("{path}.notezero.tmp");
    {
        let mut file = std::fs::File::create(&tmp_path)
            .map_err(|e| format!("Failed to create temporary file {tmp_path}: {e}"))?;
        file.write_all(data)
            .map_err(|e| format!("Failed to write temporary file {tmp_path}: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("Failed to flush temporary file {tmp_path}: {e}"))?;
    }

    let tmp_w = to_wide(&tmp_path);
    let dst_w = to_wide(path);
    let moved = unsafe {
        MoveFileExW(
            tmp_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        return Err(format!("Atomic rename failed for {path}"));
    }
    Ok(())
}

/// Formats the current local time in classic Windows Notepad F5 / `.LOG` format (`HH:MM MM/DD/YYYY`).
pub fn format_local_timestamp() -> String {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe {
        GetLocalTime(&mut st);
    }
    format!(
        "{:02}:{:02} {:02}/{:02}/{:04}",
        st.wHour, st.wMinute, st.wMonth, st.wDay, st.wYear
    )
}

fn settings_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let mut p = PathBuf::from(appdata);
    p.push("NoteZero");
    let _ = std::fs::create_dir_all(&p);
    p.push("notezero.ini");
    Some(p)
}

pub fn load_settings() -> Settings {
    let Some(path) = settings_path() else {
        return Settings::default();
    };
    match std::fs::read_to_string(path) {
        Ok(ini) => Settings::parse_ini(&ini),
        Err(_) => Settings::default(),
    }
}

pub fn save_settings(settings: &Settings) {
    if let Some(path) = settings_path() {
        let _ = std::fs::write(path, settings.to_ini());
    }
}

pub(crate) fn create_tooltip_window(hwnd: HWND, hinst: HINSTANCE) -> HWND {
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

pub(crate) fn update_tooltip_text(hwnd: HWND, tooltip_hwnd: HWND, text: &str) {
    let mut wide = to_wide(text);
    let mut ti: TTTOOLINFOW = unsafe { std::mem::zeroed() };
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
    ti.hwnd = hwnd;
    ti.uId = hwnd as usize;
    ti.lpszText = wide.as_mut_ptr();
    unsafe {
        SendMessageW(
            tooltip_hwnd,
            TTM_UPDATETIPTEXTW,
            0,
            (&mut ti as *mut TTTOOLINFOW) as LPARAM,
        );
    }
}
