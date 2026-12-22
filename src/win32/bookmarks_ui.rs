//! Win32 Line Bookmarks actions (`Ctrl+F2` / `F2` / `Shift+F2`) and GDI gutter painter.

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, Ellipse, FillRect, LineTo, MoveToEx,
    SelectObject, SetBkMode, SetTextColor, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, HDC,
    PS_SOLID, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINEINDEX, EM_POSFROMCHAR};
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

        let first_vis = SendMessageW(editor, EM_GETFIRSTVISIBLELINE, 0, 0).max(0) as usize;
        let line_h = scale_dp(18, app.dpi).max(14);
        let max_rows = ((rect.bottom - rect.top) / line_h + 2) as usize;
        let total_lines = app.tab().stats.lines.max(1);

        let old_f = SelectObject(hdc, app.ui_fonts.small);
        SetBkMode(hdc, TRANSPARENT as i32);
        let accent_br = CreateSolidBrush(app.palette.accent);
        let accent_pen = CreatePen(PS_SOLID, 1, app.palette.accent);
        let dot_d = scale_dp(8, app.dpi).max(6);
        let pad_x = scale_dp(4, app.dpi);

        for offset in 0..max_rows {
            let line0 = first_vis + offset;
            if line0 >= total_lines {
                break;
            }
            let char_idx = SendMessageW(editor, EM_LINEINDEX, line0, 0);
            if char_idx < 0 {
                break;
            }
            let pos = SendMessageW(editor, EM_POSFROMCHAR, char_idx as usize, 0);
            let rel_y = ((pos >> 16) & 0xFFFF) as i16 as i32;
            let y = rect.top + rel_y;
            if y > rect.bottom {
                break;
            }
            if y + line_h < rect.top {
                continue;
            }
            let is_bm = app.tab().bookmarks.contains(line0);
            let is_cur = app.tab().cursor_line == line0 + 1;
            if is_bm {
                let cx = rect.left + pad_x;
                let cy = y + (line_h - dot_d) / 2;
                let ob = SelectObject(hdc, accent_br);
                let op = SelectObject(hdc, accent_pen);
                Ellipse(hdc, cx, cy, cx + dot_d, cy + dot_d);
                SelectObject(hdc, ob);
                SelectObject(hdc, op);
            }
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
            let w = to_wide(&(line0 + 1).to_string());
            DrawTextW(
                hdc,
                w.as_ptr(),
                -1,
                &mut num_r,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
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
}
