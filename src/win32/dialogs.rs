//! Native Win32 dialogs (Open/Save, Font, Save Changes, About, Outline), crash-safe
//! atomic file save (via `mcp_jail::atomic_write_export_file`), `.LOG` timestamp,
//! and `%APPDATA%\NoteZero\notezero.ini` persistence.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static PORTABLE_MODE: AtomicBool = AtomicBool::new(false);

/// Enables portable mode (`--portable`) so settings & sessions stay beside `notezero.exe`.
pub fn set_portable_mode(enabled: bool) {
    PORTABLE_MODE.store(enabled, Ordering::Relaxed);
}

/// Returns the executable's directory if `--portable` was passed or `portable.txt` exists beside it.
pub fn portable_data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    if PORTABLE_MODE.load(Ordering::Relaxed) || dir.join("portable.txt").is_file() {
        Some(dir)
    } else {
        None
    }
}

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, SYSTEMTIME};
use windows_sys::Win32::Graphics::Gdi::LOGFONTW;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::UI::Controls::Dialogs::{
    ChooseFontW, GetOpenFileNameW, GetSaveFileNameW, CF_INITTOLOGFONTSTRUCT, CF_SCREENFONTS,
    CHOOSEFONTW, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Controls::{
    TTDT_INITIAL, TTF_IDISHWND, TTF_SUBCLASS, TTM_ACTIVATE, TTM_ADDTOOLW, TTM_POP,
    TTM_SETDELAYTIME, TTM_SETMAXTIPWIDTH, TTM_UPDATETIPTEXTW, TTS_ALWAYSTIP, TTS_NOPREFIX,
    TTTOOLINFOW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SendMessageW, IDNO, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION,
    MB_ICONWARNING, MB_OK, MB_YESNOCANCEL, WS_POPUP,
};

use crate::win32::modal_util::show_message_box;
use crate::win32::{from_wide, to_wide};
use notezero::core::encoding::{format_lossy_save_warning, Encoding, LossySaveChoice};
use notezero::core::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    Save,
    DontSave,
    Cancel,
}

/// Shows the Windows 11 Notepad "Do you want to save changes?" prompt.
pub fn prompt_save_changes(hwnd: HWND, doc_title: &str) -> SaveChoice {
    let msg = format!("Do you want to save changes to {doc_title}?");
    let res = show_message_box(hwnd, "NoteZero", &msg, MB_YESNOCANCEL | MB_ICONQUESTION);
    match res {
        IDYES => SaveChoice::Save,
        IDNO => SaveChoice::DontSave,
        _ => SaveChoice::Cancel,
    }
}

/// Shows a warning before overwriting a file with `?` replacement bytes under ANSI (#205).
pub fn prompt_lossy_ansi_save(
    hwnd: HWND,
    encoding: Encoding,
    lossy_count: usize,
) -> LossySaveChoice {
    let msg = format!(
        "{}\n\nYes: Save as UTF-8\nNo: Save as {} (replace with '?')\nCancel: Keep editing",
        format_lossy_save_warning(encoding, lossy_count),
        encoding.display_name(),
    );
    match show_message_box(
        hwnd,
        "Lossy Encoding Warning — NoteZero",
        &msg,
        MB_YESNOCANCEL | MB_ICONWARNING,
    ) {
        IDYES => LossySaveChoice::SaveAsUtf8,
        IDNO => LossySaveChoice::SaveLossy,
        _ => LossySaveChoice::Cancel,
    }
}

/// Displays an informational dialog box.
#[inline(never)]
pub fn show_info(hwnd: HWND, title: &str, message: &str) {
    show_message_box(hwnd, title, message, MB_OK | MB_ICONINFORMATION);
}

/// Unified Win32 Open/Save file dialog helper (`GetOpenFileNameW` / `GetSaveFileNameW`).
#[inline(never)]
pub(crate) fn file_dialog_w(
    hwnd: HWND,
    save: bool,
    default_name: &str,
    filter_spec: &str,
    default_ext: Option<&str>,
) -> Option<String> {
    let mut file_buf = vec![0u16; 4096];
    if !default_name.is_empty() {
        let init = to_wide(default_name);
        let copy_len = init.len().min(file_buf.len() - 1);
        file_buf[..copy_len].copy_from_slice(&init[..copy_len]);
    }
    let filter: Vec<u16> = filter_spec.encode_utf16().collect();
    let def_ext = default_ext.map(to_wide);

    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    if let Some(ref ext) = def_ext {
        ofn.lpstrDefExt = ext.as_ptr();
    }
    ofn.Flags = if save {
        OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST
    } else {
        OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST
    };

    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok != 0 {
        Some(from_wide(&file_buf))
    } else {
        None
    }
}

/// Opens the native Win32 File Open dialog.
pub fn open_file_dialog(hwnd: HWND) -> Option<String> {
    file_dialog_w(
        hwnd,
        false,
        "",
        "All Supported\0*.txt;*.md;*.markdown;*.json;*.jsonl;*.csv;*.tsv;*.log;*.diff;*.patch;*.yaml;*.yml;*.toml;*.xml;*.ini;*.cfg;*.conf;*.env;*.properties;*.html;*.htm;*.svg;*.rst;*.rtf;*.sql;*.one;*.onepkg\0OneNote (*.one;*.onepkg)\0*.one;*.onepkg\0Text Documents (*.txt)\0*.txt\0Markdown (*.md)\0*.md;*.markdown\0Config & Data (*.json;*.yaml;*.toml;*.xml;*.ini;*.csv)\0*.json;*.jsonl;*.yaml;*.yml;*.toml;*.xml;*.ini;*.cfg;*.conf;*.env;*.csv;*.tsv\0All Files (*.*)\0*.*\0\0",
        None,
    )
}

/// Opens the native Win32 File Save As dialog for PDF export.
pub fn save_pdf_dialog(hwnd: HWND, default_name: &str) -> Option<String> {
    file_dialog_w(
        hwnd,
        true,
        default_name,
        "PDF Document (*.pdf)\0*.pdf\0All Files (*.*)\0*.*\0\0",
        Some("pdf"),
    )
}

/// Opens the native Win32 File Save As dialog.
pub fn save_file_dialog(hwnd: HWND, default_name: &str, html_only: bool) -> Option<String> {
    if html_only {
        file_dialog_w(
            hwnd,
            true,
            default_name,
            "HTML Document (*.html)\0*.html\0All Files (*.*)\0*.*\0\0",
            Some("html"),
        )
    } else {
        file_dialog_w(
            hwnd,
            true,
            default_name,
            "Text Documents (*.txt)\0*.txt\0Markdown (*.md)\0*.md\0All Files (*.*)\0*.*\0\0",
            Some("txt"),
        )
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

/// Crash-safe atomic file write: delegates to `mcp_jail::atomic_write_export_file`
/// (exclusive sibling temp file + `sync_all()` + TOCTOU symlink check + atomic rename).
#[inline(never)]
pub fn atomic_write_file(path: &str, data: &[u8]) -> Result<(), String> {
    notezero::core::mcp_jail::atomic_write_export_file(std::path::Path::new(path), data)
        .map_err(|e| format!("Failed to save {path}: {e}"))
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
    if let Some(mut dir) = portable_data_dir() {
        dir.push("notezero.ini");
        return Some(dir);
    }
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
        let content = settings.to_ini();
        if let Some(path_str) = path.to_str() {
            let _ = atomic_write_file(path_str, content.as_bytes());
        } else {
            let _ = std::fs::write(path, content);
        }
    }
}

pub(crate) fn create_tooltip_window(hwnd: HWND, hinst: HINSTANCE) -> HWND {
    let cls = to_wide("tooltips_class32");
    let tt = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            std::ptr::null(),
            WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX,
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
            SendMessageW(tt, TTM_SETMAXTIPWIDTH, 0, 480);
            SendMessageW(tt, TTM_SETDELAYTIME, TTDT_INITIAL as usize, 300);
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
        SendMessageW(tooltip_hwnd, TTM_POP, 0, 0);
        if text.is_empty() {
            SendMessageW(tooltip_hwnd, TTM_ACTIVATE, 0, 0);
        } else {
            SendMessageW(
                tooltip_hwnd,
                TTM_UPDATETIPTEXTW,
                0,
                (&mut ti as *mut TTTOOLINFOW) as LPARAM,
            );
            SendMessageW(tooltip_hwnd, TTM_ACTIVATE, 1, 0);
        }
    }
}
