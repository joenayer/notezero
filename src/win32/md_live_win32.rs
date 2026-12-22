//! Win32 `RICHEDIT50W` Typora-style live inline Markdown styling and smart Enter list/task/quote
//! continuation (#98 Slice 1). Zero hardcoded colors — every color derives from `Palette`.

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETSEL};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use notezero::core::code_assist::utf8_lf_to_utf16_single_nl;
use notezero::core::md_live::{
    collect_markdown_live_spans, compute_markdown_enter, is_markdown_path, MdEnterAction,
    MdLiveKind, MAX_LIVE_MD_BYTES,
};

use crate::win32::app::AppState;
use crate::win32::source_highlight::{
    apply_richedit_range_format, CharFormat2W, CFM_BACKCOLOR, CFM_BOLD, CFM_COLOR, CFM_ITALIC,
    CFM_SIZE, CFM_STRIKEOUT, CFM_UNDERLINE,
};
use crate::win32::theme::Palette;
use crate::win32::to_wide;

const CFE_BOLD: u32 = 0x0001;
const CFE_ITALIC: u32 = 0x0002;
const CFE_UNDERLINE: u32 = 0x0004;
const CFE_STRIKEOUT: u32 = 0x0008;

/// A UTF-16 span in `RICHEDIT50W` 1-char-per-newline coordinates for live Markdown styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Utf16MdSpan {
    pub(crate) start_u16: i32,
    pub(crate) end_u16: i32,
    pub(crate) kind: MdLiveKind,
}

/// Collects UTF-16 live Markdown spans for `text` when `path` is a Markdown file.
pub(crate) fn collect_win32_md_spans(path: Option<&str>, text: &str) -> Vec<Utf16MdSpan> {
    if !is_markdown_path(path) || text.is_empty() || text.len() > MAX_LIVE_MD_BYTES {
        return Vec::new();
    }
    let raw = collect_markdown_live_spans(text);
    if raw.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut prev_b = 0usize;
    let mut prev_u16 = 0usize;
    for sp in raw {
        let su = if sp.start >= prev_b {
            prev_u16
                + text[prev_b..sp.start]
                    .chars()
                    .map(char::len_utf16)
                    .sum::<usize>()
        } else {
            utf8_lf_to_utf16_single_nl(text, sp.start)
        };
        let eu = su
            + text[sp.start..sp.end]
                .chars()
                .map(char::len_utf16)
                .sum::<usize>();
        prev_b = sp.end;
        prev_u16 = eu;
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

/// Computes the base editor font height in twips (1 pt = 20 twips) from `zoom_percent`.
#[inline]
pub(crate) fn base_twips_for_zoom(zoom_percent: i32) -> i32 {
    let pt = ((11 * zoom_percent.clamp(50, 300)) / 100).max(7);
    pt * 20
}

/// Resets `RICHEDIT50W` default color, background, effects, and base font size across `SCF_ALL`.
pub(crate) unsafe fn reset_richedit_base_format(
    editor: HWND,
    palette: &Palette,
    zoom_percent: i32,
) {
    let mut cf = CharFormat2W::zeroed();
    cf.dw_mask = CFM_COLOR
        | CFM_BACKCOLOR
        | CFM_BOLD
        | CFM_ITALIC
        | CFM_UNDERLINE
        | CFM_STRIKEOUT
        | CFM_SIZE;
    cf.cr_text_color = palette.text_primary;
    cf.cr_back_color = palette.window_bg;
    cf.y_height = base_twips_for_zoom(zoom_percent);
    crate::win32::source_highlight::apply_richedit_all_format(editor, palette.window_bg, &cf);
}

/// Applies all collected `Utf16MdSpan` formatting ranges to `RICHEDIT50W`.
pub(crate) unsafe fn apply_win32_md_spans(
    editor: HWND,
    spans: &[Utf16MdSpan],
    palette: &Palette,
    zoom_percent: i32,
) {
    let base_twips = base_twips_for_zoom(zoom_percent);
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
        }
        apply_richedit_range_format(editor, sp.start_u16, sp.end_u16, &cf);
    }
}

/// Handles Typora-style smart Enter continuation on Markdown tabs in Win32 (`RICHEDIT50W`/`EDIT`).
/// Returns `true` if Enter was handled (either inserted continuation or cleared empty prefix).
pub(crate) fn try_handle_win32_markdown_enter(app: &mut AppState) -> bool {
    if !is_markdown_path(app.tab().path.as_deref()) {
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
            let cur = app.tab().cursor_byte.min(app.tab().text.len());
            let start_b = cur.saturating_sub(prefix_bytes);
            let prefix_u16: usize = app.tab().text[start_b..cur]
                .chars()
                .map(char::len_utf16)
                .sum();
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
        let spans = collect_win32_md_spans(Some("notes.md"), src);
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
        assert!(collect_win32_md_spans(Some("code.rs"), src).is_empty());
        let huge = "# H\n".repeat((MAX_LIVE_MD_BYTES / 4) + 10);
        assert!(collect_win32_md_spans(Some("huge.md"), &huge).is_empty());
    }
}
