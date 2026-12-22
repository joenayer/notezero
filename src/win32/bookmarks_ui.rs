//! Win32 Line Bookmarks actions (`Ctrl+F2` / `F2` / `Shift+F2`) and GDI gutter painter.

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse, FillRect, GetTextMetricsW,
    LineTo, MoveToEx, SelectObject, SetBkMode, SetTextColor, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, HDC, PS_SOLID, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINEINDEX};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use notezero::core::bookmarks::{
    copy_bookmarked_lines, cut_bookmarked_lines, delete_bookmarked_lines, delete_unbookmarked_lines,
};
use notezero::core::design_tokens::scale_dp;

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::commands_file::copy_text_to_clipboard;
use crate::win32::parity_features::mark_content_edited;
use crate::win32::to_wide;

/// Computes DPI-scaled gutter width for always-on line numbers and bookmarks (#97).
pub(crate) fn compute_gutter_width(
    show_line_numbers: bool,
    has_bookmarks: bool,
    total_lines: usize,
    dpi: u32,
) -> i32 {
    if !show_line_numbers && !has_bookmarks {
        return 0;
    }
    let dp = if total_lines >= 100_000 {
        66
    } else if total_lines >= 10_000 {
        58
    } else {
        48
    };
    scale_dp(dp, dpi)
}

/// Width in device pixels of the left Line-Number + Bookmark gutter when active.
pub(crate) fn bookmark_gutter_width(app: &AppState) -> i32 {
    compute_gutter_width(
        app.settings.show_line_numbers,
        !app.tab().bookmarks.is_empty(),
        app.tab().stats.lines,
        app.dpi,
    )
}

/// Toggles bookmark on the current caret line (`Ctrl+F2`).
pub(crate) fn toggle_bookmark_current_line(app: &mut AppState) {
    let _ = app.poll_editor_caret();
    let line0 = app.tab().cursor_line.saturating_sub(1);
    let was_empty = app.tab().bookmarks.is_empty();
    let added = app.tab_mut().bookmarks.toggle(line0);
    let is_empty = app.tab().bookmarks.is_empty();
    let total = app.tab().bookmarks.len();
    app.status_notice = Some(StatusNotice::info(if added {
        format!("Bookmarked line {} ({total} total)", line0 + 1)
    } else {
        format!("Removed bookmark on line {} ({total} left)", line0 + 1)
    }));
    if was_empty != is_empty {
        app.layout_children();
    }
    app.invalidate();
}

/// Jumps to the next (`forward = true`, `F2`) or previous (`Shift+F2`) bookmark with wrap-around.
pub(crate) fn jump_bookmark(app: &mut AppState, forward: bool) {
    let _ = app.poll_editor_caret();
    let cur0 = app.tab().cursor_line.saturating_sub(1);
    let target = if forward {
        app.tab().bookmarks.next_after(cur0)
    } else {
        app.tab().bookmarks.prev_before(cur0)
    };
    if let Some(line0) = target {
        app.jump_to_source_line(line0 + 1);
        app.status_notice = Some(StatusNotice::info(format!("Bookmark: line {}", line0 + 1)));
    } else {
        app.status_notice = Some(StatusNotice::warn("No bookmarks in this tab"));
    }
    app.invalidate();
}

pub(crate) fn clear_bookmarks(app: &mut AppState) {
    let count = app.tab().bookmarks.len();
    app.tab_mut().bookmarks.clear();
    if count > 0 {
        app.layout_children();
    }
    app.status_notice = Some(StatusNotice::info(format!("Cleared {count} bookmarks")));
    app.invalidate();
}

pub(crate) fn invert_bookmarks(app: &mut AppState) {
    app.sync_from_editor();
    let total_lines = app.tab().text.split('\n').count().max(1);
    let was_empty = app.tab().bookmarks.is_empty();
    app.tab_mut().bookmarks.invert(total_lines);
    let now = app.tab().bookmarks.len();
    if was_empty != (now == 0) {
        app.layout_children();
    }
    app.status_notice = Some(StatusNotice::info(format!(
        "Inverted bookmarks ({now} lines bookmarked)"
    )));
    app.invalidate();
}

pub(crate) fn copy_bookmarks(app: &mut AppState) {
    app.sync_from_editor();
    let text = copy_bookmarked_lines(&app.tab().text, &app.tab().bookmarks);
    if text.is_empty() {
        app.status_notice = Some(StatusNotice::warn("No bookmarked lines to copy"));
    } else if copy_text_to_clipboard(app.hwnd, &text) {
        app.status_notice = Some(StatusNotice::info(format!(
            "Copied {} bookmarked lines",
            app.tab().bookmarks.len()
        )));
    } else {
        app.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
    }
    app.invalidate();
}

pub(crate) fn cut_bookmarks(app: &mut AppState) {
    if app.tab().read_only {
        app.status_notice = Some(StatusNotice::warn("Document is read-only"));
        app.invalidate();
        return;
    }
    app.sync_from_editor();
    let count = app.tab().bookmarks.len();
    if count == 0 {
        app.status_notice = Some(StatusNotice::warn("No bookmarked lines to cut"));
        app.invalidate();
        return;
    }
    let old_text = app.tab().text.clone();
    let mut bm = app.tab().bookmarks.clone();
    let (copied, remaining) = cut_bookmarked_lines(&old_text, &mut bm);
    let _ = copy_text_to_clipboard(app.hwnd, &copied);
    apply_bookmark_buffer_edit(app, remaining, bm, format!("Cut {count} bookmarked lines"));
}

pub(crate) fn delete_bookmarks(app: &mut AppState, unbookmarked: bool) {
    if app.tab().read_only {
        app.status_notice = Some(StatusNotice::warn("Document is read-only"));
        app.invalidate();
        return;
    }
    app.sync_from_editor();
    let old_text = app.tab().text.clone();
    let mut bm = app.tab().bookmarks.clone();
    let new_text = if unbookmarked {
        delete_unbookmarked_lines(&old_text, &mut bm)
    } else {
        delete_bookmarked_lines(&old_text, &mut bm)
    };
    let msg = if unbookmarked {
        format!("Kept {} bookmarked lines", bm.len())
    } else {
        "Deleted bookmarked lines".to_owned()
    };
    apply_bookmark_buffer_edit(app, new_text, bm, msg);
}

fn apply_bookmark_buffer_edit(
    app: &mut AppState,
    new_text: String,
    new_bm: notezero::core::bookmarks::BookmarkSet,
    notice: String,
) {
    let tab = app.tab_mut();
    tab.undo.push(new_text.clone());
    tab.text = new_text;
    tab.bookmarks = new_bm;
    tab.dirty = true;
    tab.stats = notezero::core::encoding::compute_stats(&tab.text);
    tab.reparse(false);
    app.load_active_tab_into_editor();
    mark_content_edited(app);
    app.layout_children();
    app.status_notice = Some(StatusNotice::info(notice));
    app.invalidate();
}

/// Maps a Win32 `EDIT` or `RICHEDIT50W` UTF-16 character offset to the 0-based logical line
/// index, that logical line's byte start in LF-normalized `text`, and its UTF-16 start offset.
pub(crate) fn logical_line_for_editor_utf16(
    text: &str,
    target_u16: usize,
    is_richedit: bool,
) -> (usize, usize, usize) {
    let mut line0 = 0usize;
    let mut line_byte_start = 0usize;
    let mut line_u16_start = 0usize;
    let mut cur_u16 = 0usize;
    let mut prev_cr = false;
    for (byte_idx, ch) in text.char_indices() {
        let step_u16 = if ch == '\n' {
            if is_richedit || prev_cr {
                1
            } else {
                2
            }
        } else {
            ch.len_utf16()
        };
        cur_u16 += step_u16;
        prev_cr = ch == '\r';
        if ch == '\n' {
            let next_byte = byte_idx + 1;
            if cur_u16 > target_u16 {
                break;
            }
            line0 += 1;
            line_byte_start = next_byte;
            line_u16_start = cur_u16;
        }
    }
    (line0, line_byte_start, line_u16_start)
}

/// Computes the UTF-16 offset of the next logical line after `byte_start` in `text`.
fn next_logical_line_editor_utf16(
    text: &str,
    byte_start: usize,
    u16_start: usize,
    is_richedit: bool,
) -> Option<(usize, usize)> {
    let slice = text.get(byte_start..)?;
    let mut cur_u16 = u16_start;
    let mut prev_cr = false;
    for (rel_idx, ch) in slice.char_indices() {
        let step_u16 = if ch == '\n' {
            if is_richedit || prev_cr {
                1
            } else {
                2
            }
        } else {
            ch.len_utf16()
        };
        cur_u16 += step_u16;
        prev_cr = ch == '\r';
        if ch == '\n' {
            return Some((byte_start + rel_idx + 1, cur_u16));
        }
    }
    None
}

/// Paints the left Bookmark + Line-Number gutter synced to the Win32 `EDIT` viewport.
pub(crate) fn paint_bookmark_gutter(hdc: HDC, rect: RECT, editor: HWND, app: &AppState) {
    if editor.is_null() || rect.right <= rect.left || rect.bottom <= rect.top {
        return;
    }
    unsafe {
        let bg = CreateSolidBrush(app.palette.surface_bg);
        FillRect(hdc, &rect, bg);
        DeleteObject(bg);

        let pen = CreatePen(PS_SOLID, 1, app.palette.border);
        let old_p = SelectObject(hdc, pen);
        MoveToEx(hdc, rect.right - 1, rect.top, std::ptr::null_mut());
        LineTo(hdc, rect.right - 1, rect.bottom);
        SelectObject(hdc, old_p);
        DeleteObject(pen);

        let line_h = {
            let prev = if !app.editor_font.is_null() {
                SelectObject(hdc, app.editor_font)
            } else {
                std::ptr::null_mut()
            };
            let mut tm: TEXTMETRICW = std::mem::zeroed();
            let h = if !app.editor_font.is_null()
                && GetTextMetricsW(hdc, &mut tm) != 0
                && tm.tmHeight > 0
            {
                tm.tmHeight + tm.tmExternalLeading
            } else {
                scale_dp(18, app.dpi)
            };
            if !prev.is_null() {
                SelectObject(hdc, prev);
            }
            h.max(12)
        };

        let first_vis = SendMessageW(editor, EM_GETFIRSTVISIBLELINE, 0, 0).max(0) as usize;
        let max_rows = ((rect.bottom - rect.top) / line_h + 2) as usize;
        let total_lines = app.tab().stats.lines.max(1);
        let wrapped = app.settings.word_wrap;
        let text = &app.tab().text;

        let (mut cur_line0, mut cur_byte, mut cur_u16) = if wrapped {
            let first_u16 = SendMessageW(editor, EM_LINEINDEX, first_vis, 0).max(0) as usize;
            logical_line_for_editor_utf16(text, first_u16, app.is_richedit)
        } else {
            (first_vis, 0, 0)
        };

        let old_f = SelectObject(hdc, app.ui_fonts.small);
        SetBkMode(hdc, TRANSPARENT as i32);
        let accent_br = CreateSolidBrush(app.palette.accent);
        let accent_pen = CreatePen(PS_SOLID, 1, app.palette.accent);
        let dot_d = scale_dp(8, app.dpi).max(6);
        let pad_x = scale_dp(4, app.dpi);
        let mut last_y: Option<i32> = None;

        for _ in 0..(max_rows + 2) {
            if cur_line0 >= total_lines {
                break;
            }
            let char_idx = if wrapped {
                cur_u16 as isize
            } else {
                SendMessageW(editor, EM_LINEINDEX, cur_line0, 0)
            };
            if char_idx < 0 {
                break;
            }
            let y = match crate::win32::source_highlight::editor_pos_from_char_y(
                editor,
                char_idx as usize,
                app.is_richedit,
            ) {
                Some(rel_y) => rect.top + rel_y,
                None => last_y.map_or(rect.top, |py| py + line_h),
            };
            last_y = Some(y);
            if y > rect.bottom {
                break;
            }
            if y + line_h >= rect.top {
                let is_bm = app.tab().bookmarks.contains(cur_line0);
                let is_cur = app.tab().cursor_line == cur_line0 + 1;
                if is_bm {
                    let cx = rect.left + pad_x;
                    let cy = y + (line_h - dot_d) / 2;
                    let ob = SelectObject(hdc, accent_br);
                    let op = SelectObject(hdc, accent_pen);
                    Ellipse(hdc, cx, cy, cx + dot_d, cy + dot_d);
                    SelectObject(hdc, ob);
                    SelectObject(hdc, op);
                }
                if app.settings.show_line_numbers {
                    SetTextColor(
                        hdc,
                        if is_bm {
                            app.palette.accent
                        } else if is_cur {
                            app.palette.text_primary
                        } else {
                            app.palette.text_muted
                        },
                    );
                    let mut num_r = RECT {
                        left: rect.left + pad_x + dot_d + 2,
                        top: y,
                        right: rect.right - pad_x,
                        bottom: y + line_h,
                    };
                    let w = to_wide(&(cur_line0 + 1).to_string());
                    DrawTextW(
                        hdc,
                        w.as_ptr(),
                        -1,
                        &mut num_r,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
            cur_line0 += 1;
            if wrapped {
                if let Some((nb, nu)) =
                    next_logical_line_editor_utf16(text, cur_byte, cur_u16, app.is_richedit)
                {
                    cur_byte = nb;
                    cur_u16 = nu;
                } else {
                    break;
                }
            }
        }
        SelectObject(hdc, old_f);
        DeleteObject(accent_br);
        DeleteObject(accent_pen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_gutter_width_scales_with_line_count_and_dpi() {
        assert_eq!(compute_gutter_width(false, false, 10, 96), 0);
        assert_eq!(compute_gutter_width(true, false, 10, 96), 48);
        assert_eq!(compute_gutter_width(false, true, 10, 96), 48);
        assert_eq!(compute_gutter_width(true, false, 12_500, 96), 58);
        assert_eq!(compute_gutter_width(true, false, 150_000, 96), 66);
        assert!(compute_gutter_width(true, false, 10, 144) > 48);
    }

    #[test]
    fn issue_97_logical_line_mapping_handles_wrapped_crlf_utf16_offsets() {
        let text = "hello\nworld\nthird";
        assert_eq!(logical_line_for_editor_utf16(text, 0, false), (0, 0, 0));
        assert_eq!(logical_line_for_editor_utf16(text, 3, false), (0, 0, 0));
        assert_eq!(logical_line_for_editor_utf16(text, 7, false), (1, 6, 7));
        assert_eq!(logical_line_for_editor_utf16(text, 10, false), (1, 6, 7));
        assert_eq!(logical_line_for_editor_utf16(text, 14, false), (2, 12, 14));
        assert_eq!(
            next_logical_line_editor_utf16(text, 0, 0, false),
            Some((6, 7))
        );
        assert_eq!(
            next_logical_line_editor_utf16(text, 6, 7, false),
            Some((12, 14))
        );
        assert_eq!(next_logical_line_editor_utf16(text, 12, 14, false), None);
        // RICHEDIT50W single-\r UTF-16 offsets: "hello\r" -> 6, "world\r" -> 12
        assert_eq!(logical_line_for_editor_utf16(text, 6, true), (1, 6, 6));
        assert_eq!(logical_line_for_editor_utf16(text, 12, true), (2, 12, 12));
        assert_eq!(
            next_logical_line_editor_utf16(text, 0, 0, true),
            Some((6, 6))
        );
    }
}
