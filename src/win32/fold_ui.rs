//! Win32 interactive click-to-fold gutter controls and live collapsed-region editor projection.

use windows_sys::Win32::Graphics::Gdi::{GetTextMetricsW, SelectObject, TEXTMETRICW};
use windows_sys::Win32::UI::Controls::{EM_GETFIRSTVISIBLELINE, EM_LINEINDEX};
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use notezero::core::code_fold::{
    detect_fold_regions, hidden_line_mask, project_editable_view, reconcile_projected_edit,
    visible_source_line_map, FoldRegion, FoldState,
};
use notezero::core::design_tokens::scale_dp;

use crate::win32::app::{AppState, TabState};
use crate::win32::large_file::{
    is_large_file, merge_hydrated_prefix, next_chunk_end, INITIAL_EDIT_CHUNK_BYTES,
    LARGE_FILE_THRESHOLD,
};

/// Maximum document byte size for live gutter fold-region detection (matches `LARGE_FILE_THRESHOLD`).
pub(crate) const MAX_GUTTER_FOLD_BYTES: usize = LARGE_FILE_THRESHOLD;

/// Cached per-tab fold regions and visual→source line map to keep `WM_PAINT` O(visible_rows).
#[derive(Default)]
pub(crate) struct FoldUiCache {
    valid: bool,
    doc_gen: u64,
    text_len: usize,
    path_hash: u64,
    wrapped: bool,
    collapsed: Vec<usize>,
    pub(crate) regions: Vec<FoldRegion>,
    pub(crate) vis_to_src: Vec<usize>,
    pub(crate) wrapped_text: String,
}

fn hash_opt_path(path: Option<&str>) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    if let Some(p) = path {
        for &b in p.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

/// Refreshes `tab.fold_cache` only when document generation, length, path, fold state, or wrap changed.
#[inline(never)]
pub(crate) fn sync_fold_cache(tab: &TabState, wrapped: bool) {
    let Ok(mut cache) = tab.fold_cache.try_borrow_mut() else {
        return;
    };
    let path_hash = hash_opt_path(tab.path.as_deref());
    let collapsed = tab.fold.collapsed_lines();
    let need_wrap_text = wrapped && !collapsed.is_empty();
    if cache.valid
        && cache.doc_gen == tab.doc_gen
        && cache.text_len == tab.text.len()
        && cache.path_hash == path_hash
        && cache.collapsed.as_slice() == collapsed
        && (!need_wrap_text || cache.wrapped)
    {
        return;
    }
    cache.valid = true;
    cache.doc_gen = tab.doc_gen;
    cache.text_len = tab.text.len();
    cache.path_hash = path_hash;
    cache.wrapped = need_wrap_text;
    cache.collapsed.clear();
    cache.collapsed.extend_from_slice(collapsed);
    if tab.text.len() > MAX_GUTTER_FOLD_BYTES {
        cache.regions.clear();
        cache.vis_to_src.clear();
        cache.wrapped_text.clear();
        return;
    }
    cache.regions = detect_fold_regions(&tab.text, tab.path.as_deref());
    if collapsed.is_empty() {
        cache.vis_to_src.clear();
        cache.wrapped_text.clear();
    } else if need_wrap_text {
        let proj = project_editable_view(&tab.text, &cache.regions, &tab.fold);
        cache.vis_to_src = proj.visible_source_lines;
        cache.wrapped_text = proj.text;
    } else {
        cache.vis_to_src = visible_source_line_map(&tab.text, &cache.regions, &tab.fold);
        cache.wrapped_text.clear();
    }
}

/// Dedicated right-side gutter column width for interactive `▾`/`▸` fold chevrons.
pub(crate) fn fold_column_width(dpi: u32) -> i32 {
    scale_dp(14, dpi).max(12)
}

/// Returns fold regions for the active tab (bounded for large files).
#[inline(never)]
pub(crate) fn active_fold_regions(app: &AppState) -> Vec<FoldRegion> {
    let tab = app.tab();
    if tab.text.len() > MAX_GUTTER_FOLD_BYTES {
        return Vec::new();
    }
    detect_fold_regions(&tab.text, tab.path.as_deref())
}

/// Returns `"▸"` if `line0` is a collapsed fold header, `"▾"` if expanded, or `None`.
#[inline(never)]
pub(crate) fn fold_marker_for_line(
    regions: &[FoldRegion],
    fold: &FoldState,
    line0: usize,
) -> Option<&'static str> {
    regions
        .binary_search_by_key(&line0, |r| r.start_line)
        .ok()
        .map(|_| {
            if fold.is_collapsed(line0) {
                "▸"
            } else {
                "▾"
            }
        })
}

/// Returns the text to load into the Win32 editor control plus `hydrated_bytes`.
/// When the active tab has no collapsed folds, returns the standard chunk slice with zero extra copy.
#[inline(never)]
pub(crate) fn editor_load_payload(tab: &TabState) -> (String, usize) {
    let total_len = tab.text.len();
    if tab.fold.is_empty() || total_len > MAX_GUTTER_FOLD_BYTES {
        let initial_end = if is_large_file(total_len) {
            next_chunk_end(&tab.text, 0, INITIAL_EDIT_CHUNK_BYTES)
        } else {
            total_len
        };
        return (tab.text[..initial_end].to_owned(), initial_end);
    }
    let regions = detect_fold_regions(&tab.text, tab.path.as_deref());
    let proj = project_editable_view(&tab.text, &regions, &tab.fold);
    (proj.text, total_len)
}

/// Reconciles edited visible editor text back into canonical `tab.text`, preserving hidden folds.
#[inline(never)]
pub(crate) fn reconcile_editor_text(
    canonical: &str,
    edited_visible: String,
    fold: &mut FoldState,
    path: Option<&str>,
) -> String {
    if fold.is_empty() || canonical.len() > MAX_GUTTER_FOLD_BYTES {
        return edited_visible;
    }
    reconcile_projected_edit(canonical, &edited_visible, fold, path)
}

/// Merges hydrated prefix or reconciles folded visible edits into canonical `(text, hydrated_len)`.
/// Guarantees zero truncation when crossing `MAX_GUTTER_FOLD_BYTES` (256 KiB).
#[inline(never)]
pub(crate) fn merge_or_reconcile_editor_text(
    tab: &mut TabState,
    edited_visible: String,
) -> (String, usize) {
    if tab.text.len() > MAX_GUTTER_FOLD_BYTES {
        tab.fold.unfold_all();
        return merge_hydrated_prefix(edited_visible, &tab.text, tab.editor_hydrated_bytes);
    }
    if tab.fold.is_empty() {
        return merge_hydrated_prefix(edited_visible, &tab.text, tab.editor_hydrated_bytes);
    }
    let merged = reconcile_editor_text(
        &tab.text,
        edited_visible,
        &mut tab.fold,
        tab.path.as_deref(),
    );
    if merged.len() > MAX_GUTTER_FOLD_BYTES {
        tab.fold.unfold_all();
    }
    let len = merged.len();
    (merged, len)
}

/// Maps a 0-based visual line index in the editor control to its 0-based canonical source line (O(N+R)).
pub(crate) fn visual_line_to_source(
    text: &str,
    regions: &[FoldRegion],
    fold: &FoldState,
    vis_line0: usize,
) -> usize {
    let trimmed = text.strip_suffix('\n').unwrap_or(text);
    let total = if trimmed.is_empty() {
        1
    } else {
        trimmed.split('\n').count()
    };
    if fold.is_empty() {
        return vis_line0.min(total.saturating_sub(1));
    }
    let hidden = hidden_line_mask(total, regions, fold);
    let mut vis = 0usize;
    let mut last_vis_src = 0usize;
    for (src, &is_hidden) in hidden.iter().enumerate() {
        if is_hidden {
            continue;
        }
        last_vis_src = src;
        if vis == vis_line0 {
            return src;
        }
        vis += 1;
    }
    last_vis_src
}

/// Reconciles active tab collapsed fold indices after document edits (O(1) no-op when unfolded).
#[inline(never)]
pub(crate) fn reconcile_active_tab_folds(app: &mut AppState) {
    if app.tab().fold.is_empty() {
        return;
    }
    if app.tab().text.len() > MAX_GUTTER_FOLD_BYTES {
        app.tab_mut().fold.unfold_all();
        return;
    }
    let regions = active_fold_regions(app);
    app.tab_mut().fold.reconcile_on_edit(&regions);
}

/// Reloads the projected folded editor buffer and places the caret on `anchor_source_line0`.
#[inline(never)]
fn refresh_folded_editor_view(app: &mut AppState, anchor_source_line0: usize) {
    let regions = active_fold_regions(app);
    let proj = project_editable_view(&app.tab().text, &regions, &app.tab().fold);
    let target_vis = proj.visual_line_for_source(anchor_source_line0);
    app.load_active_tab_into_editor();
    if !app.editor.is_null() {
        let char_idx = unsafe { SendMessageW(app.editor, EM_LINEINDEX, target_vis, 0) };
        if char_idx >= 0 {
            let pos = char_idx as usize;
            unsafe {
                SendMessageW(
                    app.editor,
                    windows_sys::Win32::UI::Controls::EM_SETSEL,
                    pos,
                    pos as isize,
                );
                SendMessageW(
                    app.editor,
                    windows_sys::Win32::UI::Controls::EM_SCROLLCARET,
                    0,
                    0,
                );
            }
            let _ = app.poll_editor_caret();
        }
    }
    app.invalidate();
}

/// Toggles folding at canonical 0-based `line0`, updating the live editor viewport immediately.
#[inline(never)]
pub(crate) fn toggle_fold_at_source_line(app: &mut AppState, line0: usize) {
    app.sync_from_editor();
    if app.tab().text.len() > MAX_GUTTER_FOLD_BYTES {
        app.notify_str("Code folding unavailable for files over 256 KB", true);
        return;
    }
    let regions = detect_fold_regions(&app.tab().text, app.tab().path.as_deref());
    let toggled = app.tab_mut().fold.toggle_at(&regions, line0);
    let msg = match toggled {
        Some(true) => {
            let hidden = regions
                .iter()
                .rfind(|r| {
                    app.tab().fold.is_collapsed(r.start_line)
                        && r.start_line <= line0
                        && line0 <= r.end_line
                })
                .map_or(0, |r| r.end_line.saturating_sub(r.start_line));
            format!(
                "Folded {hidden} lines ({} region(s) folded)",
                app.tab().fold.collapsed_count()
            )
        }
        Some(false) => format!(
            "Expanded block ({} region(s) folded)",
            app.tab().fold.collapsed_count()
        ),
        None => "No foldable code block at current line".to_owned(),
    };
    if toggled.is_some() {
        refresh_folded_editor_view(app, line0);
    }
    app.notify_owned(msg, false);
}

/// Toggles folding for the block at or enclosing the current caret line (`Ctrl+Alt+B`).
#[inline(never)]
pub(crate) fn toggle_fold_at_caret(app: &mut AppState) {
    app.sync_from_editor();
    let _ = app.poll_editor_caret();
    let vis_line0 = app.tab().cursor_line.saturating_sub(1);
    let regions = active_fold_regions(app);
    let src_line0 = visual_line_to_source(&app.tab().text, &regions, &app.tab().fold, vis_line0);
    toggle_fold_at_source_line(app, src_line0);
}

/// Collapses all detected foldable regions in the active tab (`Alt+0`).
#[inline(never)]
pub(crate) fn fold_all_regions(app: &mut AppState) {
    app.sync_from_editor();
    if app.tab().text.len() > MAX_GUTTER_FOLD_BYTES {
        app.notify_str("Code folding unavailable for files over 256 KB", true);
        return;
    }
    let vis_line0 = app.tab().cursor_line.saturating_sub(1);
    let regions = detect_fold_regions(&app.tab().text, app.tab().path.as_deref());
    let src_line0 = visual_line_to_source(&app.tab().text, &regions, &app.tab().fold, vis_line0);
    app.tab_mut().fold.fold_all(&regions);
    let count = app.tab().fold.collapsed_count();
    let msg = if count == 0 {
        "No foldable code regions detected".to_owned()
    } else {
        refresh_folded_editor_view(app, src_line0);
        format!("Folded all {count} code region(s)")
    };
    app.notify_owned(msg, false);
}

/// Expands all collapsed code regions in the active tab (`Alt+Shift+0`).
#[inline(never)]
pub(crate) fn unfold_all_regions(app: &mut AppState) {
    app.sync_from_editor();
    let was_empty = app.tab().fold.is_empty();
    let vis_line0 = app.tab().cursor_line.saturating_sub(1);
    let regions = active_fold_regions(app);
    let src_line0 = visual_line_to_source(&app.tab().text, &regions, &app.tab().fold, vis_line0);
    app.tab_mut().fold.unfold_all();
    if !was_empty {
        refresh_folded_editor_view(app, src_line0);
    }
    app.notify_str("Unfolded all code regions", false);
}

/// Computes editor line height in device pixels for gutter hit-testing.
fn editor_line_height(app: &AppState) -> i32 {
    unsafe {
        let hdc = windows_sys::Win32::Graphics::Gdi::GetDC(app.hwnd);
        if hdc.is_null() {
            return scale_dp(18, app.dpi).max(12);
        }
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
        windows_sys::Win32::Graphics::Gdi::ReleaseDC(app.hwnd, hdc);
        h.max(12)
    }
}

/// Pure hit-test predicate: returns `true` when `(x, y)` lies in the fold chevron column of `rect`.
pub(crate) fn is_in_fold_chevron_zone(
    rect: windows_sys::Win32::Foundation::RECT,
    x: i32,
    y: i32,
    dpi: u32,
) -> bool {
    let fold_w = fold_column_width(dpi);
    y >= rect.top && y < rect.bottom && x >= (rect.right - fold_w) && x < rect.right
}

/// Resolves the 0-based visible logical line at client coordinate `y`, handling both unwrapped
/// and `word_wrap` modes via `editor_pos_from_char_y` to match `paint_bookmark_gutter` pixel-for-pixel.
fn hit_test_visual_line(
    app: &AppState,
    rect: windows_sys::Win32::Foundation::RECT,
    y: i32,
    line_h: i32,
    total_vis: usize,
    text: &str,
) -> Option<usize> {
    let first_vis =
        unsafe { SendMessageW(app.editor, EM_GETFIRSTVISIBLELINE, 0, 0) }.max(0) as usize;
    let max_rows = ((rect.bottom - rect.top) / line_h + 2) as usize;
    let wrapped = app.settings.word_wrap;
    let (mut cur_vis0, mut cur_byte, mut cur_u16) = if wrapped {
        let first_u16 =
            unsafe { SendMessageW(app.editor, EM_LINEINDEX, first_vis, 0) }.max(0) as usize;
        crate::win32::bookmarks_ui::logical_line_for_editor_utf16(text, first_u16, app.is_richedit)
    } else {
        (first_vis, 0, 0)
    };
    let mut last_y: Option<i32> = None;
    for _ in 0..(max_rows + 2) {
        if cur_vis0 >= total_vis {
            break;
        }
        let char_idx = if wrapped {
            cur_u16 as isize
        } else {
            unsafe { SendMessageW(app.editor, EM_LINEINDEX, cur_vis0, 0) }
        };
        if char_idx < 0 {
            break;
        }
        let row_y = match unsafe {
            crate::win32::source_highlight::editor_pos_from_char_y(
                app.editor,
                char_idx as usize,
                app.is_richedit,
            )
        } {
            Some(rel_y) => rect.top + rel_y,
            None => last_y.map_or(rect.top, |py| py + line_h),
        };
        last_y = Some(row_y);
        if y >= row_y && y < row_y + line_h {
            return Some(cur_vis0);
        }
        if row_y > y {
            break;
        }
        if wrapped {
            let Some((next_b, next_u16)) =
                crate::win32::bookmarks_ui::next_logical_line_editor_utf16(
                    text,
                    cur_byte,
                    cur_u16,
                    app.is_richedit,
                )
            else {
                break;
            };
            cur_byte = next_b;
            cur_u16 = next_u16;
            cur_vis0 += 1;
        } else {
            cur_vis0 += 1;
        }
    }
    None
}

/// Handles `WM_LBUTTONDOWN` inside the left gutter fold chevron column.
/// Returns `true` if a fold region chevron was clicked and toggled.
#[inline(never)]
pub(crate) fn handle_gutter_click(app: &mut AppState, x: i32, y: i32) -> bool {
    let Some(rect) = app.bookmark_gutter_rect() else {
        return false;
    };
    if app.editor.is_null() || !is_in_fold_chevron_zone(rect, x, y, app.dpi) {
        return false;
    }
    if app.tab().text.len() > MAX_GUTTER_FOLD_BYTES {
        return false;
    }
    let line_h = editor_line_height(app);
    sync_fold_cache(app.tab(), app.settings.word_wrap);
    let target_src = {
        let tab = app.tab();
        let Ok(cache) = tab.fold_cache.try_borrow() else {
            return false;
        };
        let folded = !tab.fold.is_empty();
        let total_vis = if folded {
            cache.vis_to_src.len().max(1)
        } else {
            tab.stats.lines.max(1)
        };
        let text = if folded && app.settings.word_wrap {
            cache.wrapped_text.as_str()
        } else {
            tab.text.as_str()
        };
        let Some(vis_line0) = hit_test_visual_line(app, rect, y, line_h, total_vis, text) else {
            return false;
        };
        let src_line0 = if folded {
            cache
                .vis_to_src
                .get(vis_line0)
                .copied()
                .unwrap_or(vis_line0)
        } else {
            vis_line0
        };
        if fold_marker_for_line(&cache.regions, &tab.fold, src_line0).is_some() {
            Some(src_line0)
        } else {
            None
        }
    };
    if let Some(src_line0) = target_src {
        toggle_fold_at_source_line(app, src_line0);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use notezero::core::code_fold::{FoldKind, FoldRegion};
    use windows_sys::Win32::Foundation::RECT;

    #[test]
    fn fold_chevron_zone_hit_tests_boundaries_across_dpi() {
        let rect = RECT {
            left: 0,
            top: 40,
            right: 60,
            bottom: 400,
        };
        let w96 = fold_column_width(96);
        assert!(is_in_fold_chevron_zone(rect, rect.right - w96, 40, 96));
        assert!(is_in_fold_chevron_zone(rect, rect.right - 1, 399, 96));
        assert!(!is_in_fold_chevron_zone(rect, rect.right - w96 - 1, 40, 96));
        assert!(!is_in_fold_chevron_zone(rect, rect.right, 40, 96));
        assert!(!is_in_fold_chevron_zone(rect, rect.right - 1, 39, 96));
        assert!(!is_in_fold_chevron_zone(rect, rect.right - 1, 400, 96));
        assert!(fold_column_width(144) > w96);
        assert!(fold_column_width(192) > fold_column_width(144));
    }

    #[test]
    fn fold_marker_and_visual_line_to_source_handle_collapsed_and_trailing_nl() {
        let src = "fn a() {\n    x();\n}\nfn b() {\n    y();\n}\n";
        let regions = vec![
            FoldRegion {
                start_line: 0,
                end_line: 2,
                level: 0,
                kind: FoldKind::Brace,
            },
            FoldRegion {
                start_line: 3,
                end_line: 5,
                level: 0,
                kind: FoldKind::Brace,
            },
        ];
        let mut fold = FoldState::default();
        assert_eq!(fold_marker_for_line(&regions, &fold, 0), Some("▾"));
        assert_eq!(fold_marker_for_line(&regions, &fold, 1), None);
        assert_eq!(visual_line_to_source(src, &regions, &fold, 99), 5);

        fold.toggle_at(&regions, 0);
        assert_eq!(fold_marker_for_line(&regions, &fold, 0), Some("▸"));
        assert_eq!(fold_marker_for_line(&regions, &fold, 3), Some("▾"));
        assert_eq!(visual_line_to_source(src, &regions, &fold, 0), 0);
        assert_eq!(visual_line_to_source(src, &regions, &fold, 1), 3);
        assert_eq!(visual_line_to_source(src, &regions, &fold, 2), 4);
        assert_eq!(visual_line_to_source(src, &regions, &fold, 3), 5);
        assert_eq!(visual_line_to_source(src, &regions, &fold, 99), 5);
    }
}
