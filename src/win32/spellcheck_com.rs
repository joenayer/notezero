//! Windows 10/11 OS-native spellcheck & autocorrect via `ISpellCheckerFactory` COM API.
//!
//! Zero external crates and zero bundled dictionaries — delegates directly to the
//! Windows Spell Checking API (`msSpellCheckingFacility.dll` / `CLSID_SpellCheckerFactory`).

use std::ffi::c_void;

use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDCANCEL, IDYES, MB_ICONINFORMATION, MB_YESNOCANCEL,
};

use notezero::core::spellcheck::{
    apply_spell_correction, extract_prose_words, should_spellcheck_path, SpellIssue,
};

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::{from_wide, to_wide};

const CLSID_SPELL_CHECKER_FACTORY: GUID = GUID {
    data1: 0x7AB3_6653,
    data2: 0x1796,
    data3: 0x484B,
    data4: [0xBD, 0xFA, 0xE7, 0x4F, 0x1D, 0xB7, 0xC1, 0xDC],
};

const IID_ISPELL_CHECKER_FACTORY: GUID = GUID {
    data1: 0x8E01_8A9D,
    data2: 0x2415,
    data3: 0x4677,
    data4: [0xBF, 0x08, 0x79, 0x4E, 0xA6, 0x1F, 0x94, 0xBB],
};

#[repr(C)]
struct ComObject {
    vtable: *const *const c_void,
}

unsafe fn com_release(obj: *mut ComObject) {
    if obj.is_null() {
        return;
    }
    let release: extern "system" fn(*mut ComObject) -> u32 =
        std::mem::transmute(*(*obj).vtable.add(2));
    release(obj);
}

unsafe fn read_cotask_wide(ptr: *mut u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 && len < 1024 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    let s = from_wide(slice);
    CoTaskMemFree(ptr.cast::<c_void>());
    s
}

unsafe fn collect_suggestions(
    checker: *mut ComObject,
    word: &str,
    max_count: usize,
) -> Vec<String> {
    let mut out = Vec::new();
    let suggest_fn: extern "system" fn(*mut ComObject, *const u16, *mut *mut ComObject) -> HRESULT =
        std::mem::transmute(*(*checker).vtable.add(5));
    let wide = to_wide(word);
    let mut enum_str: *mut ComObject = std::ptr::null_mut();
    if suggest_fn(checker, wide.as_ptr(), &mut enum_str) != 0 || enum_str.is_null() {
        return out;
    }
    let next_fn: extern "system" fn(*mut ComObject, u32, *mut *mut u16, *mut u32) -> HRESULT =
        std::mem::transmute(*(*enum_str).vtable.add(3));
    for _ in 0..max_count {
        let mut raw: *mut u16 = std::ptr::null_mut();
        let mut fetched: u32 = 0;
        if next_fn(enum_str, 1, &mut raw, &mut fetched) != 0 || fetched == 0 || raw.is_null() {
            break;
        }
        let s = read_cotask_wide(raw);
        if !s.is_empty() {
            out.push(s);
        }
    }
    com_release(enum_str);
    out
}

unsafe fn check_word_with_checker(checker: *mut ComObject, word: &str) -> Option<Vec<String>> {
    let check_fn: extern "system" fn(*mut ComObject, *const u16, *mut *mut ComObject) -> HRESULT =
        std::mem::transmute(*(*checker).vtable.add(4));
    let wide = to_wide(word);
    let mut enum_err: *mut ComObject = std::ptr::null_mut();
    if check_fn(checker, wide.as_ptr(), &mut enum_err) != 0 || enum_err.is_null() {
        return None;
    }
    let next_err_fn: extern "system" fn(*mut ComObject, *mut *mut ComObject) -> HRESULT =
        std::mem::transmute(*(*enum_err).vtable.add(3));
    let mut err_obj: *mut ComObject = std::ptr::null_mut();
    let hr = next_err_fn(enum_err, &mut err_obj);
    let result = if hr == 0 && !err_obj.is_null() {
        let action_fn: extern "system" fn(*mut ComObject, *mut u32) -> HRESULT =
            std::mem::transmute(*(*err_obj).vtable.add(5));
        let mut action: u32 = 0;
        let _ = action_fn(err_obj, &mut action);
        let mut suggestions = Vec::new();
        if action == 2 {
            // CORRECTIVE_ACTION_REPLACE
            let repl_fn: extern "system" fn(*mut ComObject, *mut *mut u16) -> HRESULT =
                std::mem::transmute(*(*err_obj).vtable.add(6));
            let mut raw: *mut u16 = std::ptr::null_mut();
            if repl_fn(err_obj, &mut raw) == 0 && !raw.is_null() {
                let s = read_cotask_wide(raw);
                if !s.is_empty() {
                    suggestions.push(s);
                }
            }
        }
        if suggestions.is_empty() {
            suggestions = collect_suggestions(checker, word, 5);
        }
        com_release(err_obj);
        Some(suggestions)
    } else {
        None
    };
    com_release(enum_err);
    result
}

/// Scans `text` using the Windows OS `ISpellCheckerFactory` COM API (`en-US`).
/// Returns `Ok(issues)` or `Err(reason)` if the OS spellchecker is unavailable.
pub(crate) fn check_text_os(
    text: &str,
    max_issues: usize,
) -> Result<Vec<SpellIssue>, &'static str> {
    let words = extract_prose_words(text);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let init_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let need_uninit = init_hr == 0 || init_hr == 1;
        let mut factory: *mut ComObject = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SPELL_CHECKER_FACTORY,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISPELL_CHECKER_FACTORY,
            (&mut factory as *mut *mut ComObject).cast::<*mut c_void>(),
        );
        if hr != 0 || factory.is_null() {
            if need_uninit {
                CoUninitialize();
            }
            return Err("Windows OS spellchecker unavailable");
        }

        let create_fn: extern "system" fn(
            *mut ComObject,
            *const u16,
            *mut *mut ComObject,
        ) -> HRESULT = std::mem::transmute(*(*factory).vtable.add(5));
        let lang = to_wide("en-US");
        let mut checker: *mut ComObject = std::ptr::null_mut();
        let chr = create_fn(factory, lang.as_ptr(), &mut checker);
        com_release(factory);
        if chr != 0 || checker.is_null() {
            if need_uninit {
                CoUninitialize();
            }
            return Err("OS en-US dictionary not installed");
        }

        let mut issues = Vec::new();
        for w in words {
            if issues.len() >= max_issues {
                break;
            }
            if let Some(suggestions) = check_word_with_checker(checker, &w.word) {
                issues.push(SpellIssue {
                    byte_start: w.byte_start,
                    byte_end: w.byte_end,
                    line: w.line,
                    col: w.col,
                    word: w.word,
                    suggestions,
                });
            }
        }
        com_release(checker);
        if need_uninit {
            CoUninitialize();
        }
        Ok(issues)
    }
}

/// Toggles `settings.spellcheck_enabled` and refreshes menu checkmarks.
pub(crate) fn toggle_spellcheck(state: &mut AppState) {
    state.settings.spellcheck_enabled = !state.settings.spellcheck_enabled;
    let label = if state.settings.spellcheck_enabled {
        "OS Spellcheck enabled (F7 to check)"
    } else {
        "OS Spellcheck disabled"
    };
    state.status_notice = Some(StatusNotice::info(label));
    state.refresh_menus();
    state.invalidate();
}

/// Runs interactive OS-native spellcheck (`F7`) over the active tab with one-click Replace.
pub(crate) fn run_spellcheck_active_tab(state: &mut AppState) {
    state.sync_from_editor();
    if state.tab().read_only {
        state.status_notice = Some(StatusNotice::warn("Tab is read-only"));
        state.invalidate();
        return;
    }
    let path_hint = state.tab().path.clone();
    if !state.settings.spellcheck_enabled && !should_spellcheck_path(path_hint.as_deref()) {
        state.status_notice = Some(StatusNotice::info(
            "Spellcheck disabled for code files (enable in Edit menu)",
        ));
        state.invalidate();
        return;
    }

    let mut replaced_count = 0usize;
    let mut skipped_words: Vec<String> = Vec::new();
    let max_steps = 32usize;
    let mut cached_issues: Vec<SpellIssue> = Vec::new();
    let mut need_scan = true;

    for _ in 0..max_steps {
        let text = state.tab().text.clone();
        if need_scan {
            cached_issues = match check_text_os(&text, 64) {
                Ok(v) => v,
                Err(msg) => {
                    state.status_notice = Some(StatusNotice::warn(msg));
                    state.invalidate();
                    return;
                }
            };
            need_scan = false;
        }
        let Some(issue) = cached_issues
            .iter()
            .find(|iss| !skipped_words.iter().any(|s| s == &iss.word))
            .cloned()
        else {
            break;
        };

        state.set_editor_selection(issue.byte_start, issue.byte_end);
        let top = issue
            .suggestions
            .first()
            .cloned()
            .unwrap_or_else(|| issue.word.clone());
        let alts = if issue.suggestions.len() > 1 {
            format!("\nOther suggestions: {}", issue.suggestions[1..].join(", "))
        } else {
            String::new()
        };
        let caption = to_wide("OS Spellcheck (Windows)");
        let body = to_wide(&format!(
            "Line {}, Col {}: \"{}\"\n\nYes: Replace with \"{}\"\nNo: Ignore word\nCancel: Stop{}",
            issue.line, issue.col, issue.word, top, alts
        ));
        state.parity.modal_open = true;
        let choice = unsafe {
            MessageBoxW(
                state.hwnd,
                body.as_ptr(),
                caption.as_ptr(),
                MB_YESNOCANCEL | MB_ICONINFORMATION,
            )
        };
        state.parity.modal_open = false;

        if choice == IDCANCEL {
            break;
        } else if choice == IDYES && top != issue.word {
            let updated = apply_spell_correction(&text, &issue, &top);
            let new_pos = issue.byte_start + top.len();
            let parse_now =
                state.settings.reader_mode != notezero::core::settings::ReaderMode::Source;
            let tab = state.tab_mut();
            tab.text = updated.clone();
            tab.dirty = true;
            if tab.text.len() <= crate::win32::app::LARGE_FILE_THRESHOLD {
                tab.undo.push(updated);
            }
            tab.cursor_byte = new_pos;
            tab.reparse(parse_now);
            crate::win32::parity_features::mark_content_edited(state);
            state.load_active_tab_into_editor();
            state.set_editor_selection(new_pos, new_pos);
            replaced_count += 1;
            need_scan = true;
        } else {
            skipped_words.push(issue.word);
        }
    }

    let notice = if replaced_count > 0 {
        format!("Spellcheck complete — {replaced_count} correction(s) applied")
    } else if skipped_words.is_empty() {
        "Spellcheck complete — no spelling issues found".to_owned()
    } else {
        format!(
            "Spellcheck complete — {} word(s) ignored",
            skipped_words.len()
        )
    };
    state.status_notice = Some(StatusNotice::info(notice));
    state.invalidate();
}
