//! Native Win32 Folder-as-Workspace tree sidebar & `Ctrl+Alt+P` Quick Open controller.
//!
//! Renders inside the Fluent 2 left sidebar (`outline_rect`) with zero extra HWND bloat,
//! DPI-scaled folder/file rows, expand/collapse state, and native `SHBrowseForFolderW`.

use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, LineTo, MoveToEx, SelectObject, SetBkMode, SetTextColor,
    DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, PS_SOLID, SRCCOPY,
    TRANSPARENT,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    SHBrowseForFolderW, SHGetPathFromIDListW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS, BROWSEINFOW,
};

use notezero::core::design_tokens::{scale_dp, LayoutMetrics};
use notezero::core::workspace::{WorkspaceRow, WorkspaceTree};

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::fluent_draw::fill_round_rect;
use crate::win32::palette_dialog::show_quick_open_palette;
use crate::win32::theme::{Palette, UiFonts};
use crate::win32::{from_wide, to_wide};

#[derive(Default)]
pub struct WorkspaceUiState {
    pub tree: WorkspaceTree,
    pub show_files_sidebar: bool,
    pub scroll_y: i32,
    pub content_height: i32,
    pub hovered_idx: Option<usize>,
    hits: Vec<(RECT, usize)>,
    cached_rows: Vec<WorkspaceRow>,
}

impl WorkspaceUiState {
    pub fn set_root(&mut self, root: &Path) {
        self.tree = WorkspaceTree::scan(root);
        self.cached_rows = self.tree.visible_rows();
        self.scroll_y = 0;
        self.hovered_idx = None;
    }

    pub fn refresh_rows(&mut self) {
        self.cached_rows = self.tree.visible_rows();
    }

    pub fn scroll_by(&mut self, delta: i32, viewport_h: i32, metrics: &LayoutMetrics) {
        let body_h = (viewport_h - metrics.outline_header_h).max(1);
        let max_scroll = (self.content_height - body_h).max(0);
        self.scroll_y = (self.scroll_y + delta).clamp(0, max_scroll);
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<usize> {
        for &(r, idx) in &self.hits {
            if x >= r.left && x < r.right && y >= r.top && y < r.bottom {
                return Some(idx);
            }
        }
        None
    }

    pub fn row_at(&self, idx: usize) -> Option<&WorkspaceRow> {
        self.cached_rows.get(idx)
    }

    /// Paints the Fluent 2 Workspace Files sidebar into `rect`.
    pub fn paint(
        &mut self,
        hdc: HDC,
        rect: RECT,
        palette: &Palette,
        fonts: &UiFonts,
        metrics: &LayoutMetrics,
    ) {
        let w = (rect.right - rect.left).max(1);
        let h = (rect.bottom - rect.top).max(1);
        let dpi = metrics.dpi;
        self.hits.clear();

        unsafe {
            let mem_dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, h);
            let old_bmp = SelectObject(mem_dc, bmp);

            let bg = CreateSolidBrush(palette.outline_bg);
            let full = RECT {
                left: 0,
                top: 0,
                right: w,
                bottom: h,
            };
            FillRect(mem_dc, &full, bg);
            DeleteObject(bg);
            SetBkMode(mem_dc, TRANSPARENT as i32);

            // Header bar showing workspace folder name & file count.
            let header_h = metrics.outline_header_h;
            let header_text = if self.tree.is_empty() {
                "FILES (No Folder)".to_owned()
            } else {
                format!(
                    "FILES · {} ({})",
                    self.tree.root_name(),
                    self.tree.total_files()
                )
            };
            let mut hr = RECT {
                left: scale_dp(12, dpi),
                top: 0,
                right: w - scale_dp(8, dpi),
                bottom: header_h,
            };
            let hw = to_wide(&header_text);
            let old_f = SelectObject(mem_dc, fonts.small);
            SetTextColor(mem_dc, palette.text_muted);
            DrawTextW(
                mem_dc,
                hw.as_ptr(),
                -1,
                &mut hr,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            // Hairline divider under header.
            let pen = CreatePen(PS_SOLID, 1, palette.border);
            let old_p = SelectObject(mem_dc, pen);
            MoveToEx(mem_dc, 0, header_h - 1, std::ptr::null_mut());
            LineTo(mem_dc, w, header_h - 1);
            MoveToEx(mem_dc, w - 1, 0, std::ptr::null_mut());
            LineTo(mem_dc, w - 1, h);
            SelectObject(mem_dc, old_p);
            DeleteObject(pen);

            let row_h = scale_dp(26, dpi);
            let body_top = header_h + scale_dp(4, dpi);
            self.content_height = (self.cached_rows.len() as i32) * row_h + scale_dp(12, dpi);
            let max_scroll = (self.content_height - (h - body_top)).max(0);
            self.scroll_y = self.scroll_y.clamp(0, max_scroll);

            SelectObject(mem_dc, fonts.ui);
            let mut y = body_top - self.scroll_y;
            for (idx, row) in self.cached_rows.iter().enumerate() {
                if y + row_h >= header_h && y < h {
                    let row_rect = RECT {
                        left: scale_dp(6, dpi),
                        top: y,
                        right: w - scale_dp(8, dpi),
                        bottom: y + row_h - scale_dp(2, dpi),
                    };
                    if self.hovered_idx == Some(idx) {
                        fill_round_rect(mem_dc, row_rect, palette.hover_bg, scale_dp(4, dpi));
                    }
                    let indent = scale_dp(10 + (row.depth.min(6) as i32) * 12, dpi);
                    let glyph = if row.is_dir {
                        if row.expanded {
                            "▾ "
                        } else {
                            "▸ "
                        }
                    } else {
                        "  "
                    };
                    let label = format!("{glyph}{}", row.name);
                    let lw = to_wide(&label);
                    let mut tr = RECT {
                        left: indent,
                        top: row_rect.top,
                        right: row_rect.right - scale_dp(4, dpi),
                        bottom: row_rect.bottom,
                    };
                    SetTextColor(
                        mem_dc,
                        if row.is_dir {
                            palette.accent
                        } else {
                            palette.text_primary
                        },
                    );
                    DrawTextW(
                        mem_dc,
                        lw.as_ptr(),
                        -1,
                        &mut tr,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    self.hits.push((
                        RECT {
                            left: rect.left + row_rect.left,
                            top: rect.top + row_rect.top,
                            right: rect.left + row_rect.right,
                            bottom: rect.top + row_rect.bottom,
                        },
                        idx,
                    ));
                }
                y += row_h;
            }

            SelectObject(mem_dc, old_f);
            BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(bmp);
            DeleteDC(mem_dc);
        }
    }
}

/// Ensures `state.parity.workspace` has a scanned root, falling back to the active tab's
/// parent directory or current working directory.
pub(crate) fn ensure_workspace_root(state: &mut AppState) -> bool {
    if !state.parity.workspace.tree.is_empty() {
        return true;
    }
    let fallback: Option<PathBuf> = state
        .tab()
        .path
        .as_deref()
        .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
        .or_else(|| std::env::current_dir().ok());
    if let Some(dir) = fallback {
        state.parity.workspace.set_root(&dir);
        return true;
    }
    false
}

/// Prompts the user to pick a folder via Win32 `SHBrowseForFolderW` and opens it as Workspace.
pub(crate) fn open_workspace_folder(state: &mut AppState) {
    let title = to_wide("Select Folder as Workspace");
    let mut bi: BROWSEINFOW = unsafe { std::mem::zeroed() };
    bi.hwndOwner = state.hwnd;
    bi.lpszTitle = title.as_ptr();
    bi.ulFlags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;

    state.parity.modal_open = true;
    let pidl = unsafe { SHBrowseForFolderW(&bi) };
    state.parity.modal_open = false;
    if pidl.is_null() {
        return;
    }
    let mut buf = vec![0u16; 4096];
    let ok = unsafe { SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) };
    unsafe {
        CoTaskMemFree(pidl.cast());
    }
    if ok == 0 {
        return;
    }
    let folder = from_wide(&buf);
    if folder.is_empty() {
        return;
    }
    state.parity.workspace.set_root(Path::new(&folder));
    state.parity.workspace.show_files_sidebar = true;
    state.settings.show_outline = true;
    let count = state.parity.workspace.tree.total_files();
    state.status_notice = Some(StatusNotice::info(format!(
        "Workspace: {} ({count} files)",
        state.parity.workspace.tree.root_name()
    )));
    state.refresh_menus();
    state.layout_children();
    state.invalidate();
}

/// Toggles the left sidebar between Workspace Files tree and Document Outline.
pub(crate) fn toggle_workspace_tree(state: &mut AppState) {
    if state.settings.show_outline && state.parity.workspace.show_files_sidebar {
        state.parity.workspace.show_files_sidebar = false;
        state.settings.show_outline = false;
    } else {
        ensure_workspace_root(state);
        state.parity.workspace.show_files_sidebar = true;
        state.settings.show_outline = true;
    }
    state.refresh_menus();
    state.layout_children();
    state.invalidate();
}

/// Opens the `Ctrl+Alt+O` Quick Open fuzzy file switcher over the active workspace.
pub(crate) fn open_quick_open_dialog(state: &mut AppState) {
    if !ensure_workspace_root(state) {
        state.status_notice = Some(StatusNotice::warn("Open a folder first"));
        state.invalidate();
        return;
    }
    show_quick_open_palette(state);
}

/// Handles a left-click inside the Workspace Files sidebar (toggles dir or opens file).
pub(crate) fn handle_workspace_click(state: &mut AppState, x: i32, y: i32) -> bool {
    let Some(idx) = state.parity.workspace.hit_test(x, y) else {
        return false;
    };
    let Some(row) = state.parity.workspace.row_at(idx).cloned() else {
        return false;
    };
    if row.is_dir {
        state.parity.workspace.tree.toggle_dir(&row.rel_path);
        state.parity.workspace.refresh_rows();
        state.invalidate();
    } else if let Some(path_str) = row.full_path.to_str() {
        state.open_file_async(path_str, None);
    }
    true
}
