//! Win32 `RICHEDIT50W` Typora-style live inline Markdown styling and smart Enter list/task/quote
//! continuation (#98 Slice 1). Zero hardcoded colors — every color derives from `Palette`.

use windows_sys::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Controls::{
    EM_GETMODIFY, EM_GETSEL, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetParent, GetPropW, RemovePropW, SendMessageW, SetPropW, WM_CHAR, WM_KEYDOWN, WM_NCDESTROY,
};

use notezero::core::code_assist::{
    clamp_char_boundary, compute_auto_indent, utf8_lf_to_utf16_single_nl,
};
use notezero::core::md_live::{
    active_lines_byte_range, collect_markdown_live_spans_focused, compute_markdown_enter,
    is_markdown_path, MdEnterAction, MdLiveKind, MAX_LIVE_MD_BYTES,
};
use notezero::core::md_table_edit::{
    format_markdown_table, insert_markdown_table, table_cycle_col_align, table_smart_enter,
    table_tab_navigate, TableEdit,
};

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::source_highlight::{
    apply_richedit_range_format, CharFormat2W, CFM_BACKCOLOR, CFM_BOLD, CFM_COLOR, CFM_ITALIC,
    CFM_SIZE, CFM_STRIKEOUT, CFM_UNDERLINE, WM_APP_AUTO_INDENT,
};
use crate::win32::theme::Palette;
use crate::win32::{
    to_wide, IDM_EDIT_MD_FORMAT_TABLE, IDM_EDIT_MD_INSERT_TABLE, IDM_EDIT_MD_TABLE_ALIGN,
};

const CFE_BOLD: u32 = 0x0001;
const CFE_ITALIC: u32 = 0x0002;
const CFE_UNDERLINE: u32 = 0x0004;
const CFE_STRIKEOUT: u32 = 0x0008;
const CFM_HIDDEN: u32 = 0x0100;
const CFE_HIDDEN: u32 = 0x0100;

/// A UTF-16 span in `RICHEDIT50W` 1-char-per-newline coordinates for live Markdown styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Utf16MdSpan {
    pub(crate) start_u16: i32,
    pub(crate) end_u16: i32,
    pub(crate) kind: MdLiveKind,
}

/// Counts UTF-16 code units in `s`, treating `\r\n` as 1 unit (matching `RICHEDIT50W`).
pub(crate) fn utf16_single_nl_len(s: &str) -> usize {
    let bytes = s.as_bytes();
    let mut total = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            total += 1;
            i += 2;
        } else {
            let ch = s[i..].chars().next().unwrap_or('\0');
            total += ch.len_utf16();
            i += ch.len_utf8();
        }
    }
    total
}

/// Converts a `RICHEDIT50W` UTF-16 offset (1 unit per `\r\n`) back into a UTF-8 byte offset.
pub(crate) fn utf16_single_nl_to_utf8(s: &str, target_u16: usize) -> usize {
    let bytes = s.as_bytes();
    let mut u16_pos = 0usize;
    let mut i = 0usize;
    while i < bytes.len() && u16_pos < target_u16 {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            u16_pos += 1;
            i += 2;
        } else {
            let ch = s[i..].chars().next().unwrap_or('\0');
            u16_pos += ch.len_utf16();
            i += ch.len_utf8();
        }
    }
    i
}

/// Converts an `EM_GETSEL` UTF-16 selection `(sel_s, sel_e)` to an ordered UTF-8 byte range.
pub(crate) fn win32_sel_to_focus_range(text: &str, sel_s: u32, sel_e: u32) -> (usize, usize) {
    let a = utf16_single_nl_to_utf8(text, sel_s as usize);
    let b = if sel_s == sel_e {
        a
    } else {
        utf16_single_nl_to_utf8(text, sel_e as usize)
    };
    (a.min(b), a.max(b))
}

/// Returns `true` when the Win32 editor caret/selection moved to a different line range than
/// `app.md_live_focus`, meaning concealed Markdown markers should be refreshed.
pub(crate) fn should_refresh_win32_md_focus(app: &mut AppState) -> bool {
    let Some(prev) = app.md_live_focus else {
        return false;
    };
    if app.editor.is_null() || !is_markdown_path(app.tab().path.as_deref()) {
        return false;
    }
    if unsafe { SendMessageW(app.editor, EM_GETMODIFY, 0, 0) } != 0 {
        app.sync_from_editor();
    }
    let (mut sel_s, mut sel_e): (u32, u32) = (0, 0);
    unsafe {
        SendMessageW(
            app.editor,
            EM_GETSEL,
            (&mut sel_s as *mut u32) as WPARAM,
            (&mut sel_e as *mut u32) as LPARAM,
        );
    }
    let (fs, fe) = win32_sel_to_focus_range(&app.tab().text, sel_s, sel_e);
    active_lines_byte_range(&app.tab().text, fs, fe) != prev
}

/// Collects UTF-16 live Markdown spans for `text` when `path` is a Markdown file.
pub(crate) fn collect_win32_md_spans(
    path: Option<&str>,
    text: &str,
    focus: Option<(usize, usize)>,
) -> Vec<Utf16MdSpan> {
    if !is_markdown_path(path) || text.is_empty() || text.len() > MAX_LIVE_MD_BYTES {
        return Vec::new();
    }
    let raw = collect_markdown_live_spans_focused(text, focus);
    if raw.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut prev_start_b = 0usize;
    let mut prev_start_u16 = 0usize;
    for sp in raw {
        let su = if sp.start >= prev_start_b {
            prev_start_u16 + utf16_single_nl_len(&text[prev_start_b..sp.start])
        } else {
            utf8_lf_to_utf16_single_nl(text, sp.start)
        };
        let eu = su + utf16_single_nl_len(&text[sp.start..sp.end]);
        prev_start_b = sp.start;
        prev_start_u16 = su;
        if eu > su {
            out.push(Utf16MdSpan {
                start_u16: su as i32,
                end_u16: eu as i32,
                kind: sp.kind,
            });
        }
    }
    out
}

/// Computes the base editor font height in twips (1 pt = 20 twips) from `font_size_pt` and `zoom_percent`.
#[inline]
pub(crate) fn base_twips_for_font(font_size_pt: i32, zoom_percent: i32) -> i32 {
    let base_pt = font_size_pt.clamp(6, 72);
    let zoom = zoom_percent.clamp(25, 500);
    ((base_pt * 20 * zoom) / 100).max(120)
}

/// Resets `RICHEDIT50W` default color, background, and effects across `SCF_ALL`.
/// Only sets `CFM_SIZE` when `reset_size` is true so non-Markdown tabs keep their `WM_SETFONT` size.
pub(crate) unsafe fn reset_richedit_base_format(
    editor: HWND,
    palette: &Palette,
    base_twips: i32,
    reset_size: bool,
) {
    let mut cf = CharFormat2W::zeroed();
    cf.dw_mask = CFM_COLOR
        | CFM_BACKCOLOR
        | CFM_BOLD
        | CFM_ITALIC
        | CFM_UNDERLINE
        | CFM_STRIKEOUT
        | CFM_HIDDEN;
    cf.cr_text_color = palette.text_primary;
    cf.cr_back_color = palette.window_bg;
    if reset_size {
        cf.dw_mask |= CFM_SIZE;
        cf.y_height = base_twips;
    }
    crate::win32::source_highlight::apply_richedit_all_format(editor, palette.window_bg, &cf);
}

/// Applies all collected `Utf16MdSpan` formatting ranges to `RICHEDIT50W`.
pub(crate) unsafe fn apply_win32_md_spans(
    editor: HWND,
    spans: &[Utf16MdSpan],
    palette: &Palette,
    base_twips: i32,
) {
    for sp in spans {
        let mut cf = CharFormat2W::zeroed();
        match sp.kind {
            MdLiveKind::Heading1 => {
                cf.dw_mask = CFM_BOLD | CFM_COLOR | CFM_SIZE;
                cf.dw_effects = CFE_BOLD;
                cf.cr_text_color = palette.accent;
                cf.y_height = (base_twips * 145) / 100;
            }
            MdLiveKind::Heading2 => {
                cf.dw_mask = CFM_BOLD | CFM_COLOR | CFM_SIZE;
                cf.dw_effects = CFE_BOLD;
                cf.cr_text_color = palette.accent;
                cf.y_height = (base_twips * 128) / 100;
            }
            MdLiveKind::Heading3 => {
                cf.dw_mask = CFM_BOLD | CFM_COLOR | CFM_SIZE;
                cf.dw_effects = CFE_BOLD;
                cf.cr_text_color = palette.accent;
                cf.y_height = (base_twips * 114) / 100;
            }
            MdLiveKind::Heading4 => {
                cf.dw_mask = CFM_BOLD | CFM_COLOR;
                cf.dw_effects = CFE_BOLD;
                cf.cr_text_color = palette.accent;
            }
            MdLiveKind::Bold => {
                cf.dw_mask = CFM_BOLD;
                cf.dw_effects = CFE_BOLD;
            }
            MdLiveKind::Italic => {
                cf.dw_mask = CFM_ITALIC;
                cf.dw_effects = CFE_ITALIC;
            }
            MdLiveKind::Strike | MdLiveKind::TaskDone => {
                cf.dw_mask = CFM_STRIKEOUT | CFM_COLOR;
                cf.dw_effects = CFE_STRIKEOUT;
                cf.cr_text_color = palette.text_muted;
            }
            MdLiveKind::InlineCode => {
                cf.dw_mask = CFM_COLOR | CFM_BACKCOLOR;
                cf.cr_text_color = palette.alert_tip;
                cf.cr_back_color = palette.code_bg;
            }
            MdLiveKind::LinkText => {
                cf.dw_mask = CFM_UNDERLINE | CFM_COLOR;
                cf.dw_effects = CFE_UNDERLINE;
                cf.cr_text_color = palette.accent;
            }
            MdLiveKind::Quote => {
                cf.dw_mask = CFM_ITALIC | CFM_COLOR;
                cf.dw_effects = CFE_ITALIC;
                cf.cr_text_color = palette.text_muted;
            }
            MdLiveKind::CodeFence => {
                cf.dw_mask = CFM_COLOR | CFM_BACKCOLOR;
                cf.cr_text_color = palette.alert_note;
                cf.cr_back_color = palette.code_bg;
            }
            MdLiveKind::Marker => {
                cf.dw_mask = CFM_COLOR;
                cf.cr_text_color = palette.text_muted;
            }
            MdLiveKind::HiddenMarker => {
                cf.dw_mask = CFM_HIDDEN | CFM_COLOR;
                cf.dw_effects = CFE_HIDDEN;
                cf.cr_text_color = palette.text_muted;
            }
        }
        apply_richedit_range_format(editor, sp.start_u16, sp.end_u16, &cf);
    }
}

const PROP_EAT_TAB: [u16; 7] = [78, 90, 69, 84, 97, 98, 0];

/// Intercepts `Tab` / `Shift+Tab` in the subclassed editor for Markdown table cell navigation.
pub(crate) unsafe fn handle_subclass_tab_key(hwnd: HWND, msg: u32, wparam: WPARAM) -> bool {
    if msg == WM_NCDESTROY {
        RemovePropW(hwnd, PROP_EAT_TAB.as_ptr());
        return false;
    }
    if msg == WM_KEYDOWN
        && wparam == VK_TAB as usize
        && GetKeyState(VK_CONTROL as i32) >= 0
        && GetKeyState(VK_MENU as i32) >= 0
    {
        RemovePropW(hwnd, PROP_EAT_TAB.as_ptr());
        let p = GetParent(hwnd);
        let code = 1 + usize::from(GetKeyState(VK_SHIFT as i32) < 0);
        if !p.is_null() && SendMessageW(p, WM_APP_AUTO_INDENT, code, 0) != 0 {
            SetPropW(hwnd, PROP_EAT_TAB.as_ptr(), 1usize as HANDLE);
            return true;
        }
    }
    if msg == WM_CHAR
        && wparam == b'\t' as usize
        && !GetPropW(hwnd, PROP_EAT_TAB.as_ptr()).is_null()
    {
        RemovePropW(hwnd, PROP_EAT_TAB.as_ptr());
        return true;
    }
    false
}

/// Converts a UTF-8 byte offset in LF-normalized `text` to Win32 editor UTF-16 code units.
fn utf8_to_win32_u16(text: &str, byte_idx: usize, is_richedit: bool) -> usize {
    let b = clamp_char_boundary(text, byte_idx);
    if is_richedit {
        utf16_single_nl_len(&text[..b])
    } else {
        text[..b]
            .chars()
            .map(|c| if c == '\n' { 2 } else { c.len_utf16() })
            .sum()
    }
}

fn apply_win32_table_edit(app: &mut AppState, edit: &TableEdit) -> bool {
    let text = app.tab().text.clone();
    let is_rich = app.is_richedit;
    if edit.replace_start == edit.replace_end && edit.replacement.is_empty() {
        let s = utf8_to_win32_u16(&text, edit.select_start, is_rich);
        let e = utf8_to_win32_u16(&text, edit.select_end, is_rich);
        unsafe {
            SendMessageW(app.editor, EM_SETSEL, s as WPARAM, e as LPARAM);
            SendMessageW(app.editor, EM_SCROLLCARET, 0, 0);
        }
        return true;
    }
    let rs = utf8_to_win32_u16(&text, edit.replace_start, is_rich);
    let re = utf8_to_win32_u16(&text, edit.replace_end, is_rich);
    let crlf = edit.replacement.replace('\n', "\r\n");
    let wide = to_wide(&crlf);
    let mut updated = String::with_capacity(text.len() + edit.replacement.len());
    updated.push_str(&text[..clamp_char_boundary(&text, edit.replace_start)]);
    updated.push_str(&edit.replacement);
    updated.push_str(&text[clamp_char_boundary(&text, edit.replace_end)..]);
    let ss = utf8_to_win32_u16(&updated, edit.select_start, is_rich);
    let se = utf8_to_win32_u16(&updated, edit.select_end, is_rich);
    unsafe {
        SendMessageW(app.editor, EM_SETSEL, rs as WPARAM, re as LPARAM);
        SendMessageW(app.editor, EM_REPLACESEL, 1, wide.as_ptr() as LPARAM);
        SendMessageW(app.editor, EM_SETSEL, ss as WPARAM, se as LPARAM);
        SendMessageW(app.editor, EM_SCROLLCARET, 0, 0);
    }
    true
}

/// Handles `WM_APP_AUTO_INDENT` on the main window (`wparam`: 0=Enter, 1=Tab, 2=Shift+Tab).
pub(crate) fn handle_auto_indent(app: &mut AppState, wparam: WPARAM) -> LRESULT {
    if app.editor.is_null() || app.tab().read_only {
        return 0;
    }
    app.sync_from_editor();
    if wparam == 1 || wparam == 2 {
        return LRESULT::from(try_handle_win32_markdown_table_tab(app, wparam == 2));
    }
    if try_handle_win32_markdown_enter(app) {
        return 1;
    }
    let indent = compute_auto_indent(&app.tab().text, app.tab().cursor_byte, false, 4);
    if indent.is_empty() {
        return 0;
    }
    let wide = to_wide(&format!("\r\n{indent}"));
    unsafe {
        SendMessageW(app.editor, EM_REPLACESEL, 1, wide.as_ptr() as LPARAM);
    }
    1
}

/// Handles Typora-style `Tab` / `Shift+Tab` inside a Markdown table on Win32.
pub(crate) fn try_handle_win32_markdown_table_tab(app: &mut AppState, reverse: bool) -> bool {
    let path = app.tab().path.as_deref();
    if path.is_some() && !is_markdown_path(path) {
        return false;
    }
    let Some(edit) = table_tab_navigate(&app.tab().text, app.tab().cursor_byte, reverse) else {
        return false;
    };
    apply_win32_table_edit(app, &edit)
}

/// Executes Insert Table / Format Table / Cycle Column Alignment commands from menu or Command Palette.
pub(crate) fn run_win32_table_command(app: &mut AppState, cmd: usize) {
    if app.editor.is_null() || crate::win32::text_actions::reject_if_read_only(app) {
        return;
    }
    app.sync_from_editor();
    match cmd {
        IDM_EDIT_MD_INSERT_TABLE => {
            let (md, sel_s, sel_e) = insert_markdown_table(3, 2);
            let cur = clamp_char_boundary(&app.tab().text, app.tab().cursor_byte);
            let need_nl = cur > 0 && !app.tab().text[..cur].ends_with('\n');
            let prefix = if need_nl { "\n" } else { "" };
            let mut full = String::with_capacity(prefix.len() + md.len() + 1);
            full.push_str(prefix);
            full.push_str(&md);
            full.push('\n');
            let edit = TableEdit {
                replace_start: cur,
                replace_end: cur,
                replacement: full,
                select_start: cur + prefix.len() + sel_s,
                select_end: cur + prefix.len() + sel_e,
            };
            apply_win32_table_edit(app, &edit);
        }
        IDM_EDIT_MD_FORMAT_TABLE => {
            if let Some(edit) = format_markdown_table(&app.tab().text, app.tab().cursor_byte) {
                apply_win32_table_edit(app, &edit);
            } else {
                app.status_notice =
                    Some(StatusNotice::info("Place cursor inside a Markdown table."));
                app.invalidate();
            }
        }
        IDM_EDIT_MD_TABLE_ALIGN => {
            if let Some(edit) = table_cycle_col_align(&app.tab().text, app.tab().cursor_byte) {
                apply_win32_table_edit(app, &edit);
            } else {
                app.status_notice =
                    Some(StatusNotice::info("Place cursor inside a Markdown table."));
                app.invalidate();
            }
        }
        _ => {}
    }
}

/// Handles Typora-style smart Enter continuation on Markdown tabs in Win32 (`RICHEDIT50W`/`EDIT`).
/// Returns `true` if Enter was handled (table row, list/task/quote continuation, or empty prefix clear).
pub(crate) fn try_handle_win32_markdown_enter(app: &mut AppState) -> bool {
    let path = app.tab().path.as_deref();
    let is_md = is_markdown_path(path);
    if path.is_some() && !is_md {
        return false;
    }
    let mut sel_s: u32 = 0;
    let mut sel_e: u32 = 0;
    unsafe {
        SendMessageW(
            app.editor,
            EM_GETSEL,
            (&mut sel_s as *mut u32) as WPARAM,
            (&mut sel_e as *mut u32) as LPARAM,
        );
    }
    if sel_s != sel_e {
        return false;
    }
    if let Some(edit) = table_smart_enter(&app.tab().text, app.tab().cursor_byte) {
        return apply_win32_table_edit(app, &edit);
    }
    if !is_md {
        return false;
    }
    let Some(action) = compute_markdown_enter(&app.tab().text, app.tab().cursor_byte) else {
        return false;
    };
    match action {
        MdEnterAction::Insert(ins) => {
            let crlf = ins.replace('\n', "\r\n");
            let wide = to_wide(&crlf);
            unsafe {
                SendMessageW(app.editor, EM_REPLACESEL, 1, wide.as_ptr() as LPARAM);
            }
            true
        }
        MdEnterAction::ClearEmptyPrefix(prefix_bytes) => {
            let text = &app.tab().text;
            let cur = clamp_char_boundary(text, app.tab().cursor_byte);
            let start_b = cur.saturating_sub(prefix_bytes);
            if !text.is_char_boundary(start_b) || !text.is_char_boundary(cur) {
                return false;
            }
            let prefix_u16 = utf8_to_win32_u16(text, cur, app.is_richedit)
                .saturating_sub(utf8_to_win32_u16(text, start_b, app.is_richedit));
            let del_start = (sel_s as usize).saturating_sub(prefix_u16);
            let empty = to_wide("");
            unsafe {
                SendMessageW(app.editor, EM_SETSEL, del_start as WPARAM, sel_s as LPARAM);
                SendMessageW(app.editor, EM_REPLACESEL, 1, empty.as_ptr() as LPARAM);
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_98_win32_md_spans_handle_surrogates_and_size_cap() {
        let src = "# 😀 Hi\n**bold**";
        let spans = collect_win32_md_spans(Some("notes.md"), src, None);
        // "# " = 2 u16, "😀 Hi" = 2 + 1 + 2 = 5 u16 -> [2, 7)
        let h1 = spans.iter().find(|s| s.kind == MdLiveKind::Heading1);
        assert!(h1.is_some());
        if let Some(h) = h1 {
            assert_eq!((h.start_u16, h.end_u16), (2, 7));
        }
        let bold = spans.iter().find(|s| s.kind == MdLiveKind::Bold);
        assert!(bold.is_some());
        if let Some(b) = bold {
            // "# 😀 Hi\n**" = 2 + 5 + 1 + 2 = 10, "bold" = 4 -> [10, 14)
            assert_eq!((b.start_u16, b.end_u16), (10, 14));
        }
        assert!(collect_win32_md_spans(Some("code.rs"), src, None).is_empty());
        let huge = "# H\n".repeat((MAX_LIVE_MD_BYTES / 4) + 10);
        assert!(collect_win32_md_spans(Some("huge.md"), &huge, None).is_empty());
        // CRLF single-newline alignment + nested blockquote spans + custom base font size
        let crlf = "# A\r\n> *hi*\r\n**ok**";
        let crlf_spans = collect_win32_md_spans(Some("crlf.md"), crlf, Some((0, 0)));
        let ok = crlf_spans.iter().find(|s| s.kind == MdLiveKind::Bold);
        assert!(ok.is_some());
        if let Some(b) = ok {
            // "# A\n> *hi*\n**" = 4 + 7 + 2 = 13, "ok" = 2 -> [13, 15)
            assert_eq!((b.start_u16, b.end_u16), (13, 15));
        }
        // Inactive "**" markers on line 3 are concealed when caret is on line 1
        assert!(crlf_spans
            .iter()
            .any(|s| s.kind == MdLiveKind::HiddenMarker && (s.start_u16, s.end_u16) == (11, 13)));
        assert_eq!(
            utf16_single_nl_to_utf8(src, 10),
            src.find("bold").unwrap_or(0)
        );
        assert_eq!(base_twips_for_font(14, 100), 280);
        assert_eq!(base_twips_for_font(11, 105), 231);
    }
}
