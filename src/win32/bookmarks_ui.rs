//! Win32 Line Bookmarks actions (`Ctrl+F2` / `F2` / `Shift+F2`) and GDI gutter painter.

use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetTextMetricsW, SelectObject, SetBkMode, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    HDC, TEXTMETRICW, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINEINDEX};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use notezero::core::bookmarks::{
    copy_bookmarked_lines, cut_bookmarked_lines, delete_bookmarked_lines, delete_unbookmarked_lines,
};
use notezero::core::design_tokens::scale_dp;

use crate::win32::app::AppState;
use crate::win32::commands_file::copy_text_to_clipboard;
use crate::win32::fluent_draw::{draw_line_color, draw_text_in, fill_circle, fill_solid_rect};
use crate::win32::parity_features::mark_content_edited;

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
        78
    } else if total_lines >= 10_000 {
        70
    } else {
        60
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
    app.set_notice(
        if added {
            format!("Bookmarked line {} ({total} total)", line0 + 1)
        } else {
            format!("Removed bookmark on line {} ({total} left)", line0 + 1)
        },
        false,
    );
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
        app.set_notice(format!("Bookmark: line {}", line0 + 1), false);
    } else {
        app.set_notice_str("No bookmarks in this tab", true);
    }
    app.invalidate();
}

pub(crate) fn clear_bookmarks(app: &mut AppState) {
    let count = app.tab().bookmarks.len();
    app.tab_mut().bookmarks.clear();
    if count > 0 {
        app.layout_children();
    }
    app.notify_owned(format!("Cleared {count} bookmarks"), false);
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
    app.notify_owned(
        format!("Inverted bookmarks ({now} lines bookmarked)"),
        false,
    );
}

pub(crate) fn copy_bookmarks(app: &mut AppState) {
    app.sync_from_editor();
    let text = copy_bookmarked_lines(&app.tab().text, &app.tab().bookmarks);
    if text.is_empty() {
        app.set_notice_str("No bookmarked lines to copy", true);
    } else if copy_text_to_clipboard(app.hwnd, &text) {
        app.set_notice(
            format!("Copied {} bookmarked lines", app.tab().bookmarks.len()),
            false,
        );
    } else {
        app.set_notice_str("Clipboard busy — try again", true);
    }
    app.invalidate();
}

pub(crate) fn cut_bookmarks(app: &mut AppState) {
    if app.tab().read_only {
        app.notify_str("Document is read-only", true);
        return;
    }
    app.sync_from_editor();
    let count = app.tab().bookmarks.len();
    if count == 0 {
        app.notify_str("No bookmarked lines to cut", true);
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
        app.notify_str("Document is read-only", true);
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
    app.set_notice(notice, false);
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
pub(crate) fn next_logical_line_editor_utf16(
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
        fill_solid_rect(hdc, &rect, app.palette.surface_bg);
        draw_line_color(
            hdc,
            rect.right - 1,
            rect.top,
            rect.right - 1,
            rect.bottom,
            app.palette.border,
        );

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
        let tab = app.tab();
        crate::win32::fold_ui::sync_fold_cache(tab, app.settings.word_wrap);
        let Ok(cache) = tab.fold_cache.try_borrow() else {
            return;
        };
        let fold_regions = cache.regions.as_slice();
        let folded = !tab.fold.is_empty();
        let total_vis_lines = if folded {
            cache.vis_to_src.len().max(1)
        } else {
            tab.stats.lines.max(1)
        };
        let wrapped = app.settings.word_wrap;
        let text: &str = if folded && wrapped {
            cache.wrapped_text.as_str()
        } else {
            tab.text.as_str()
        };

        let (mut cur_vis0, mut cur_byte, mut cur_u16) = if wrapped {
            let first_u16 = SendMessageW(editor, EM_LINEINDEX, first_vis, 0).max(0) as usize;
            logical_line_for_editor_utf16(text, first_u16, app.is_richedit)
        } else {
            (first_vis, 0, 0)
        };

        let old_f = SelectObject(hdc, app.ui_fonts.small);
        SetBkMode(hdc, TRANSPARENT as i32);
        let dot_d = scale_dp(8, app.dpi).max(6);
        let pad_x = scale_dp(4, app.dpi);
        let fold_w = crate::win32::fold_ui::fold_column_width(app.dpi);
        let mut last_y: Option<i32> = None;

        for _ in 0..(max_rows + 2) {
            if cur_vis0 >= total_vis_lines {
                break;
            }
            let src_line0 = if folded {
                cache.vis_to_src.get(cur_vis0).copied().unwrap_or(cur_vis0)
            } else {
                cur_vis0
            };
            let char_idx = if wrapped {
                cur_u16 as isize
            } else {
                SendMessageW(editor, EM_LINEINDEX, cur_vis0, 0)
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
                let is_bm = app.tab().bookmarks.contains(src_line0);
                let is_cur = app.tab().cursor_line == cur_vis0 + 1;
                let is_mc = app.parity.multi_cursor.is_multi()
                    && app
                        .parity
                        .multi_cursor
                        .carets()
                        .binary_search_by_key(&src_line0, |c| c.line)
                        .is_ok();
                if is_mc {
                    let bar = RECT {
                        left: rect.left,
                        top: y + 2,
                        right: rect.left + scale_dp(3, app.dpi).max(2),
                        bottom: y + line_h - 2,
                    };
                    fill_solid_rect(hdc, &bar, app.palette.accent);
                }
                if is_bm {
                    let cx = rect.left + pad_x + dot_d / 2;
                    let cy = y + line_h / 2;
                    fill_circle(hdc, cx, cy, dot_d, app.palette.accent);
                }
                if app.settings.show_line_numbers {
                    let color = if is_bm {
                        app.palette.accent
                    } else if is_cur {
                        app.palette.text_primary
                    } else {
                        app.palette.text_muted
                    };
                    let mut num_r = RECT {
                        left: rect.left + pad_x + dot_d + 2,
                        top: y,
                        right: rect.right - fold_w,
                        bottom: y + line_h,
                    };
                    draw_text_in(
                        hdc,
                        std::ptr::null_mut(),
                        color,
                        &(src_line0 + 1).to_string(),
                        &mut num_r,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
                if let Some(marker) = crate::win32::fold_ui::fold_marker_for_line(
                    fold_regions,
                    &app.tab().fold,
                    src_line0,
                ) {
                    let mut mr = RECT {
                        left: rect.right - fold_w,
                        top: y,
                        right: rect.right - 2,
                        bottom: y + line_h,
                    };
                    let col = if marker == "▸" {
                        app.palette.accent
                    } else {
                        app.palette.text_muted
                    };
                    draw_text_in(
                        hdc,
                        std::ptr::null_mut(),
                        col,
                        marker,
                        &mut mr,
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
            cur_vis0 += 1;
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_97_gutter_width_scales_with_line_count_and_dpi() {
        assert_eq!(compute_gutter_width(false, false, 10, 96), 0);
        assert_eq!(compute_gutter_width(true, false, 10, 96), 60);
        assert_eq!(compute_gutter_width(false, true, 10, 96), 60);
        assert_eq!(compute_gutter_width(true, false, 12_500, 96), 70);
        assert_eq!(compute_gutter_width(true, false, 150_000, 96), 78);
        assert!(compute_gutter_width(true, false, 10, 144) > 60);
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
