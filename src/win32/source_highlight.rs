//! Win32 live source syntax highlighting, bracket matching, and auto-indent via `RICHEDIT50W`
//! (`Msftedit.dll`, built into Windows XP SP1–Windows 11) with graceful fallback to `"EDIT"` (#97 Slice 2).

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{InvalidateRect, HFONT};
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
use windows_sys::Win32::UI::Controls::{
    EM_GETFIRSTVISIBLELINE, EM_GETMODIFY, EM_GETSEL, EM_LINESCROLL, EM_POSFROMCHAR,
    EM_SETLIMITTEXT, EM_SETMODIFY, EM_SETSEL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, GetParent, GetPropW, RemovePropW, SendMessageW, SetPropW,
    SetWindowLongPtrW, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_NOHIDESEL, GWLP_WNDPROC,
    HMENU, WM_APP, WM_CHAR, WM_COMMAND, WM_NCDESTROY, WM_PASTE, WM_SETFONT, WM_SETREDRAW, WM_USER,
    WS_CHILD, WS_HSCROLL, WS_VSCROLL,
};

use notezero::core::code_assist::{find_matching_bracket, utf8_lf_to_utf16_single_nl};
use notezero::core::syntax::{detect_lang_from_path, tokenize_code_line, SyntaxTokenKind};

use crate::win32::app::AppState;
use crate::win32::md_live_win32 as md_live;
use crate::win32::theme::Palette;
use crate::win32::to_wide;

/// Maximum buffer size (64 KiB) for synchronous Win32 live syntax highlighting.
pub(crate) const MAX_LIVE_SYNTAX_BYTES: usize = 64 * 1024;

/// Custom message sent from the subclassed editor to its parent `AppState` window on Enter.
pub(crate) const WM_APP_AUTO_INDENT: u32 = WM_APP + 43;

const EM_EXLIMITTEXT: u32 = WM_USER + 53;
const EM_EXSETSEL: u32 = WM_USER + 55;
const EM_PASTESPECIAL: u32 = WM_USER + 64;
const EM_SETBKGNDCOLOR: u32 = WM_USER + 67;
const EM_SETCHARFORMAT: u32 = WM_USER + 68;
const EM_SETEVENTMASK: u32 = WM_USER + 69;
const EM_AUTOURLDETECT: u32 = WM_USER + 91;

const ENM_CHANGE: usize = 0x0000_0001;
const ENM_SCROLL: usize = 0x0000_0004;

const SCF_SELECTION: usize = 0x0001;
const SCF_ALL: usize = 0x0004;

pub(crate) const CFM_BOLD: u32 = 0x0000_0001;
pub(crate) const CFM_ITALIC: u32 = 0x0000_0002;
pub(crate) const CFM_UNDERLINE: u32 = 0x0000_0004;
pub(crate) const CFM_STRIKEOUT: u32 = 0x0000_0008;
pub(crate) const CFM_SIZE: u32 = 0x8000_0000;
pub(crate) const CFM_COLOR: u32 = 0x4000_0000;
pub(crate) const CFM_BACKCOLOR: u32 = 0x0400_0000;
const CF_UNICODETEXT: usize = 13;

#[repr(C)]
struct CharRange {
    cp_min: i32,
    cp_max: i32,
}

/// Exact Win32 `CHARFORMAT2W` layout (116 bytes, `#pragma pack(4)` equivalent).
#[repr(C)]
#[derive(Default)]
pub(crate) struct CharFormat2W {
    cb_size: u32,
    pub(crate) dw_mask: u32,
    pub(crate) dw_effects: u32,
    pub(crate) y_height: i32,
    y_offset: i32,
    pub(crate) cr_text_color: u32,
    b_char_set: u8,
    b_pitch_and_family: u8,
    sz_face_name: [u16; 32],
    w_weight: u16,
    s_spacing: i16,
    pub(crate) cr_back_color: u32,
    lcid: u32,
    dw_reserved: u32,
    s_style: i16,
    w_kerning: u16,
    b_underline_type: u8,
    b_animation: u8,
    b_rev_author: u8,
    b_underline_color: u8,
}

impl CharFormat2W {
    pub(crate) fn zeroed() -> Self {
        Self {
            cb_size: std::mem::size_of::<Self>() as u32,
            ..Self::default()
        }
    }
}

/// A UTF-16 span addressed in `RICHEDIT50W` 1-char-per-newline coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Utf16HighlightSpan {
    pub(crate) start_u16: i32,
    pub(crate) end_u16: i32,
    pub(crate) kind: SyntaxTokenKind,
}

static RICHEDIT_LOADED: OnceLock<bool> = OnceLock::new();
// UTF-16 null-terminated property keys: "NZOrig" and "NZRich"
const PROP_ORIG_PROC: [u16; 7] = [78, 90, 79, 114, 105, 103, 0];
const PROP_IS_RICH: [u16; 7] = [78, 90, 82, 105, 99, 104, 0];

/// Loads `Msftedit.dll` once per process so `RICHEDIT50W` is registered.
pub(crate) fn ensure_richedit_loaded() -> bool {
    *RICHEDIT_LOADED.get_or_init(|| {
        let dll = to_wide("Msftedit.dll");
        let h = unsafe { LoadLibraryW(dll.as_ptr()) };
        !h.is_null()
    })
}

unsafe fn create_editor_hwnd(class: &str, style: u32, parent: HWND, hinst: HINSTANCE) -> HWND {
    let cls = to_wide(class);
    let empty = to_wide("");
    CreateWindowExW(
        0,
        cls.as_ptr(),
        empty.as_ptr(),
        style,
        0,
        0,
        100,
        100,
        parent,
        crate::win32::IDC_EDITOR as HMENU,
        hinst,
        std::ptr::null(),
    )
}

/// Creates the Win32 `RICHEDIT50W` editor child window (with graceful fallback to `"EDIT"`),
/// configures limits/theme/font, and installs the auto-indent & plain-paste subclass.
pub(crate) fn create_win32_editor(
    parent: HWND,
    hinst: HINSTANCE,
    word_wrap: bool,
    editor_font: HFONT,
    palette: &Palette,
) -> (HWND, bool) {
    let style = WS_CHILD
        | WS_VSCROLL
        | (ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32
        | if word_wrap {
            0
        } else {
            WS_HSCROLL | ES_AUTOHSCROLL as u32
        };
    let (hwnd, is_rich) = unsafe {
        let mut h = if ensure_richedit_loaded() {
            create_editor_hwnd("RICHEDIT50W", style, parent, hinst)
        } else {
            std::ptr::null_mut()
        };
        let rich = !h.is_null();
        if h.is_null() {
            h = create_editor_hwnd("EDIT", style, parent, hinst);
        }
        if rich {
            configure_richedit(h, palette);
        } else {
            SendMessageW(h, EM_SETLIMITTEXT, 0, 0);
        }
        SendMessageW(h, WM_SETFONT, editor_font as WPARAM, 1);
        (h, rich)
    };
    install_editor_subclass(hwnd, is_rich);
    (hwnd, is_rich)
}

/// Configures `RICHEDIT50W` limits, event mask, plain-text URL behavior, and theme colors.
pub(crate) fn configure_richedit(hwnd: HWND, palette: &Palette) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        SendMessageW(hwnd, EM_EXLIMITTEXT, 0, 0x7FFF_FFFF);
        SendMessageW(
            hwnd,
            EM_SETEVENTMASK,
            0,
            (ENM_CHANGE | ENM_SCROLL) as LPARAM,
        );
        SendMessageW(hwnd, EM_AUTOURLDETECT, 0, 0);
    }
    apply_richedit_theme(hwnd, palette);
}

/// Applies the active palette background and default foreground color to `RICHEDIT50W`.
pub(crate) fn apply_richedit_theme(hwnd: HWND, palette: &Palette) {
    if hwnd.is_null() {
        return;
    }
    let mut cf = CharFormat2W::zeroed();
    cf.dw_mask = CFM_COLOR | CFM_BACKCOLOR;
    cf.cr_text_color = palette.text_primary;
    cf.cr_back_color = palette.window_bg;
    unsafe {
        SendMessageW(hwnd, EM_SETBKGNDCOLOR, 0, palette.window_bg as LPARAM);
        SendMessageW(
            hwnd,
            EM_SETCHARFORMAT,
            SCF_ALL,
            (&cf as *const CharFormat2W) as LPARAM,
        );
    }
}

/// Pastes plain Unicode text into `RICHEDIT50W` (preventing HTML/RTF formatting injection),
/// or falls back to `WM_PASTE` for classic `EDIT`.
pub(crate) fn paste_plain_text(hwnd: HWND, is_richedit: bool) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if is_richedit {
            SendMessageW(hwnd, EM_PASTESPECIAL, CF_UNICODETEXT, 0);
        } else {
            SendMessageW(hwnd, WM_PASTE, 0, 0);
        }
    }
}

/// Unified `EM_POSFROMCHAR` Y-coordinate query for both `RICHEDIT50W` and classic `EDIT`.
pub(crate) unsafe fn editor_pos_from_char_y(
    editor: HWND,
    char_idx: usize,
    is_richedit: bool,
) -> Option<i32> {
    if is_richedit {
        let mut pt = POINT { x: 0, y: 0 };
        SendMessageW(
            editor,
            EM_POSFROMCHAR,
            (&mut pt as *mut POINT) as WPARAM,
            char_idx as LPARAM,
        );
        Some(pt.y)
    } else {
        let pos = SendMessageW(editor, EM_POSFROMCHAR, char_idx, 0);
        if pos == -1 {
            None
        } else {
            Some(((pos >> 16) & 0xFFFF) as i16 as i32)
        }
    }
}

/// Installs the per-HWND editor subclass for auto-indent on Enter and plain-text paste.
pub(crate) fn install_editor_subclass(hwnd: HWND, is_richedit: bool) {
    if hwnd.is_null() {
        return;
    }
    let self_proc = editor_subclass_proc as *const () as usize;
    unsafe {
        if !GetPropW(hwnd, PROP_ORIG_PROC.as_ptr()).is_null() {
            return;
        }
        SetPropW(
            hwnd,
            PROP_IS_RICH.as_ptr(),
            usize::from(is_richedit) as HANDLE,
        );
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, self_proc as isize) as usize;
        if prev != 0 && prev != self_proc {
            SetPropW(hwnd, PROP_ORIG_PROC.as_ptr(), prev as HANDLE);
        }
    }
}

unsafe extern "system" fn editor_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let is_rich = !GetPropW(hwnd, PROP_IS_RICH.as_ptr()).is_null();
    if msg == WM_PASTE && is_rich {
        let p = GetParent(hwnd);
        if !p.is_null() {
            SendMessageW(p, WM_COMMAND, super::IDM_EDIT_PASTE, 0);
        } else {
            SendMessageW(hwnd, EM_PASTESPECIAL, CF_UNICODETEXT, 0);
        }
        return 0;
    }
    if crate::win32::multicursor_ui::handle_subclass_mc_msg(hwnd, msg, wparam, lparam)
        || md_live::handle_subclass_tab_key(hwnd, msg, wparam)
    {
        return 0;
    }
    if msg == WM_CHAR && wparam == b'\r' as usize {
        let parent = GetParent(hwnd);
        if !parent.is_null() && SendMessageW(parent, WM_APP_AUTO_INDENT, 0, 0) != 0 {
            return 0;
        }
    }
    let orig = GetPropW(hwnd, PROP_ORIG_PROC.as_ptr()) as usize;
    if msg == WM_NCDESTROY {
        RemovePropW(hwnd, PROP_ORIG_PROC.as_ptr());
        RemovePropW(hwnd, PROP_IS_RICH.as_ptr());
    }
    if orig != 0 {
        type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
        let f = std::mem::transmute::<usize, Proc>(orig);
        CallWindowProcW(Some(f), hwnd, msg, wparam, lparam)
    } else {
        0
    }
}

/// Handles `TIMER_CARET_SYNC`: polls caret, expires status notices, and invalidates status + gutter.
pub(crate) fn on_caret_sync_timer(hwnd: HWND, state: &mut AppState) {
    let mut repaint_sb = state.poll_editor_caret();
    if let Some(ref notice) = state.status_notice {
        let ttl_ms = if notice.warning { 6000 } else { 3500 };
        if notice.created_at.elapsed().as_millis() >= ttl_ms {
            state.status_notice = None;
            repaint_sb = true;
        }
    }
    if repaint_sb {
        crate::win32::find_bar::refresh_badge(state);
        for r in [state.status_bar_rect(), state.bookmark_gutter_rect()]
            .into_iter()
            .flatten()
        {
            unsafe { InvalidateRect(hwnd, &r, 0) };
        }
    }
}

/// Handles `WM_APP_AUTO_INDENT` (Enter / Tab / Shift+Tab Markdown table & code assist).
pub(crate) fn handle_auto_indent(app: &mut AppState, wparam: WPARAM) -> LRESULT {
    md_live::handle_auto_indent(app, wparam)
}

/// Maps `SyntaxTokenKind` to a `Palette` `COLORREF` (zero hardcoded colors outside `theme.rs`).
fn token_color(kind: SyntaxTokenKind, palette: &Palette) -> Option<u32> {
    match kind {
        SyntaxTokenKind::Keyword => Some(palette.accent),
        SyntaxTokenKind::StringLit => Some(palette.alert_tip),
        SyntaxTokenKind::Comment => Some(palette.text_muted),
        SyntaxTokenKind::Number => Some(palette.alert_warning),
        SyntaxTokenKind::TypeName => Some(palette.alert_important),
        SyntaxTokenKind::MacroOrAttr => Some(palette.alert_note),
        SyntaxTokenKind::Plain => None,
    }
}

/// Collects non-plain UTF-16 highlight spans in `RICHEDIT50W` 1-char-per-newline offsets.
pub(crate) fn collect_utf16_spans(path: Option<&str>, text: &str) -> Vec<Utf16HighlightSpan> {
    if text.is_empty() || text.len() > MAX_LIVE_SYNTAX_BYTES {
        return Vec::new();
    }
    let Some(lang) = detect_lang_from_path(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut line_u16: usize = 0;
    for segment in text.split_inclusive('\n') {
        let line = segment.strip_suffix('\n').unwrap_or(segment);
        let tokens = tokenize_code_line(line, lang);
        let mut cur_byte = 0usize;
        let mut cur_u16 = line_u16;
        for tok in tokens {
            if tok.start > cur_byte && tok.start <= line.len() {
                cur_u16 += line[cur_byte..tok.start]
                    .chars()
                    .map(char::len_utf16)
                    .sum::<usize>();
                cur_byte = tok.start;
            }
            let end_b = tok.end.min(line.len());
            let span_u16: usize = if end_b > cur_byte {
                line[cur_byte..end_b].chars().map(char::len_utf16).sum()
            } else {
                0
            };
            if tok.kind != SyntaxTokenKind::Plain && span_u16 > 0 {
                out.push(Utf16HighlightSpan {
                    start_u16: cur_u16 as i32,
                    end_u16: (cur_u16 + span_u16) as i32,
                    kind: tok.kind,
                });
            }
            cur_u16 += span_u16;
            cur_byte = end_b;
        }
        line_u16 += segment.chars().map(char::len_utf16).sum::<usize>();
    }
    out
}

/// Applies `EM_SETBKGNDCOLOR` + `EM_SETCHARFORMAT(SCF_ALL)` to `RICHEDIT50W`.
#[inline(never)]
pub(crate) unsafe fn apply_richedit_all_format(editor: HWND, bg: u32, cf: &CharFormat2W) {
    SendMessageW(editor, EM_SETBKGNDCOLOR, 0, bg as LPARAM);
    SendMessageW(
        editor,
        EM_SETCHARFORMAT,
        SCF_ALL,
        (cf as *const CharFormat2W) as LPARAM,
    );
}

/// Applies a custom `CharFormat2W` to UTF-16 range `[start, end)` in `RICHEDIT50W`.
#[inline(never)]
pub(crate) unsafe fn apply_richedit_range_format(
    editor: HWND,
    start: i32,
    end: i32,
    cf: &CharFormat2W,
) {
    let cr = CharRange {
        cp_min: start,
        cp_max: end,
    };
    SendMessageW(editor, EM_EXSETSEL, 0, (&cr as *const CharRange) as LPARAM);
    SendMessageW(
        editor,
        EM_SETCHARFORMAT,
        SCF_SELECTION,
        (cf as *const CharFormat2W) as LPARAM,
    );
}

#[inline(never)]
unsafe fn set_range_color(editor: HWND, start: i32, end: i32, mask: u32, fg: u32, bg: u32) {
    let mut cf = CharFormat2W::zeroed();
    cf.dw_mask = mask;
    cf.cr_text_color = fg;
    cf.cr_back_color = bg;
    apply_richedit_range_format(editor, start, end, &cf);
}

unsafe fn paint_bracket_pair(editor: HWND, (a, b): (i32, i32), bg: u32) {
    set_range_color(editor, a, a + 1, CFM_BACKCOLOR, 0, bg);
    set_range_color(editor, b, b + 1, CFM_BACKCOLOR, 0, bg);
}

/// Applies live syntax highlighting (or Typora-style live Markdown) + bracket highlight to `RICHEDIT50W`.
pub(crate) fn apply_win32_live_syntax(app: &mut AppState) {
    if !app.is_richedit || app.editor.is_null() {
        return;
    }
    let path = app.tab().path.as_deref();
    let text = &app.tab().text;
    let spans = collect_utf16_spans(path, text);
    let (mut sel_s, mut sel_e): (u32, u32) = (0, 0);
    unsafe {
        SendMessageW(
            app.editor,
            EM_GETSEL,
            (&mut sel_s as *mut u32) as WPARAM,
            (&mut sel_e as *mut u32) as LPARAM,
        );
    }
    let focus_bytes = md_live::win32_sel_to_focus_range(text, sel_s, sel_e);
    let md_spans = if spans.is_empty() {
        md_live::collect_win32_md_spans(path, text, Some(focus_bytes))
    } else {
        Vec::new()
    };
    let new_brackets = find_matching_bracket(text, app.tab().cursor_byte).map(|(a, b)| {
        (
            utf8_lf_to_utf16_single_nl(text, a) as i32,
            utf8_lf_to_utf16_single_nl(text, b) as i32,
        )
    });
    let has_spans = !spans.is_empty() || !md_spans.is_empty();
    if !has_spans && !app.syntax_applied && app.bracket_pair_u16.is_none() && new_brackets.is_none()
    {
        return;
    }

    let (editor, palette) = (app.editor, app.palette);
    let base_twips =
        md_live::base_twips_for_font(app.settings.font_size, app.settings.zoom_percent);
    let has_md = !md_spans.is_empty();
    let md_focus = has_md.then(|| {
        notezero::core::md_live::active_lines_byte_range(text, focus_bytes.0, focus_bytes.1)
    });
    let reset_size = has_md || app.md_live_focus.is_some();
    app.suppress_change = true;
    unsafe {
        let first_vis = SendMessageW(editor, EM_GETFIRSTVISIBLELINE, 0, 0) as i32;
        let modified = SendMessageW(editor, EM_GETMODIFY, 0, 0);
        SendMessageW(editor, WM_SETREDRAW, 0, 0);

        md_live::reset_richedit_base_format(editor, &palette, base_twips, reset_size);
        for sp in spans {
            if let Some(fg) = token_color(sp.kind, &palette) {
                set_range_color(editor, sp.start_u16, sp.end_u16, CFM_COLOR, fg, 0);
            }
        }
        if !md_spans.is_empty() {
            md_live::apply_win32_md_spans(editor, &md_spans, &palette, base_twips);
        }
        if let Some(pair) = new_brackets {
            paint_bracket_pair(editor, pair, palette.find_highlight_bg);
        }

        SendMessageW(editor, EM_SETSEL, sel_s as WPARAM, sel_e as LPARAM);
        let cur_vis = SendMessageW(editor, EM_GETFIRSTVISIBLELINE, 0, 0) as i32;
        if cur_vis != first_vis {
            SendMessageW(editor, EM_LINESCROLL, 0, (first_vis - cur_vis) as LPARAM);
        }
        SendMessageW(editor, EM_SETMODIFY, modified as WPARAM, 0);
        SendMessageW(editor, WM_SETREDRAW, 1, 0);
        InvalidateRect(editor, std::ptr::null(), 0);
    }
    app.syntax_applied = has_spans;
    app.md_live_focus = md_focus;
    app.bracket_pair_u16 = new_brackets;
    app.suppress_change = false;
}

/// Lightweight O(1) bracket-pair + live Markdown focus-line update on caret movement.
pub(crate) fn update_win32_bracket_highlight(app: &mut AppState) {
    if !app.is_richedit || app.editor.is_null() {
        return;
    }
    if md_live::should_refresh_win32_md_focus(app) {
        apply_win32_live_syntax(app);
        return;
    }
    let new_brackets =
        find_matching_bracket(&app.tab().text, app.tab().cursor_byte).map(|(a, b)| {
            (
                utf8_lf_to_utf16_single_nl(&app.tab().text, a) as i32,
                utf8_lf_to_utf16_single_nl(&app.tab().text, b) as i32,
            )
        });
    if new_brackets == app.bracket_pair_u16 {
        return;
    }
    let old = app.bracket_pair_u16;
    let editor = app.editor;
    let palette = app.palette;
    app.suppress_change = true;
    unsafe {
        let mut sel_s: u32 = 0;
        let mut sel_e: u32 = 0;
        SendMessageW(
            editor,
            EM_GETSEL,
            (&mut sel_s as *mut u32) as WPARAM,
            (&mut sel_e as *mut u32) as LPARAM,
        );
        let modified = SendMessageW(editor, EM_GETMODIFY, 0, 0);
        SendMessageW(editor, WM_SETREDRAW, 0, 0);
        if let Some(pair) = old {
            paint_bracket_pair(editor, pair, palette.window_bg);
        }
        if let Some(pair) = new_brackets {
            paint_bracket_pair(editor, pair, palette.find_highlight_bg);
        }
        SendMessageW(editor, EM_SETSEL, sel_s as WPARAM, sel_e as LPARAM);
        SendMessageW(editor, EM_SETMODIFY, modified as WPARAM, 0);
        SendMessageW(editor, WM_SETREDRAW, 1, 0);
        InvalidateRect(editor, std::ptr::null(), 0);
    }
    app.bracket_pair_u16 = new_brackets;
    app.suppress_change = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_charformat2w_matches_win32_abi_layout() {
        assert_eq!(std::mem::size_of::<CharFormat2W>(), 116);
        assert_eq!(std::mem::offset_of!(CharFormat2W, cr_text_color), 20);
        assert_eq!(std::mem::offset_of!(CharFormat2W, cr_back_color), 96);
    }

    #[test]
    fn issue_97_win32_utf16_spans_handle_surrogates_and_size_cap() {
        let src = "// 😀\nlet n = 7;\n";
        let spans = collect_utf16_spans(Some("demo.rs"), src);
        let kw = spans.iter().find(|s| s.kind == SyntaxTokenKind::Keyword);
        assert_eq!(kw.map(|k| (k.start_u16, k.end_u16)), Some((6, 9)));
        assert!(collect_utf16_spans(Some("plain.txt"), src).is_empty());
        let huge = "let a = 1;\n".repeat((MAX_LIVE_SYNTAX_BYTES / 11) + 10);
        assert!(collect_utf16_spans(Some("huge.rs"), &huge).is_empty());
    }
}
