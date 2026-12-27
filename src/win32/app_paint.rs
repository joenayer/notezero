//! Paint handlers for `AppState` (tab bar, Fluent 2 Command Bar, outline sidebar, reader view,
//! split-view divider, and status bar).

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, FillRect, PAINTSTRUCT};

use notezero::core::design_tokens::scale_dp;
use notezero::core::reader::DocFormat;
use notezero::core::settings::ReaderMode;

use crate::win32::app::AppState;
use crate::win32::async_load::paint_load_bar;
use crate::win32::command_bar::paint_command_bar;
use crate::win32::fluent_draw::fill_round_rect;
use crate::win32::large_file::is_large_file;
use crate::win32::outline_bar::{paint_outline_bar, OutlinePaintCtx};
use crate::win32::reader_view::{paint_reader_view, ReaderPaintOpts};
use crate::win32::status_bar::{paint_status_bar, StatusInfo, StatusNoticeKind};
use crate::win32::tab_bar::{paint_tab_bar, TabBarPaintCtx, TabSummary};

#[inline]
fn rects_intersect(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top
}

impl AppState {
    pub(crate) fn tab_summaries(&self) -> Vec<TabSummary> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| TabSummary {
                title: t.title.clone(),
                full_path: t.path.clone(),
                badge: t.format.badge(),
                dirty: t.is_unsaved(),
                active: i == self.active,
            })
            .collect()
    }

    pub(crate) fn handle_paint(&mut self) {
        let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
        let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
        let dirty = ps.rcPaint;
        let cr = self.client_rect();
        let tab_r = self.tab_bar_rect();
        let cmd_r = self.command_bar_rect();
        let metrics = self.metrics;

        if rects_intersect(&dirty, &tab_r) {
            let tab_summaries = self.tab_summaries();
            let tab_ctx = TabBarPaintCtx {
                tabs: &tab_summaries,
                mode: self.settings.reader_mode,
                show_outline: self.settings.show_outline,
                state: &self.tab_bar,
                palette: &self.palette,
                fonts: &self.ui_fonts,
                metrics: &metrics,
            };
            paint_tab_bar(hdc, tab_r, &tab_ctx);
        }

        if rects_intersect(&dirty, &cmd_r) {
            paint_command_bar(
                hdc,
                cmd_r,
                &self.command_bar,
                &self.palette,
                &self.ui_fonts,
                &metrics,
            );
            let load_frame = self.loader.current_frame();
            if load_frame.visible {
                paint_load_bar(hdc, cmd_r, load_frame, &self.palette, self.dpi);
            }
        }

        if self.find_bar.visible {
            let fb_top = cmd_r.bottom;
            let fb_r = RECT {
                left: cr.left,
                top: fb_top,
                right: cr.right,
                bottom: fb_top + self.find_bar.height(&metrics),
            };
            if rects_intersect(&dirty, &fb_r) {
                unsafe {
                    FillRect(hdc, &fb_r, self.surface_brush);
                    crate::win32::fluent_draw::draw_line_color(
                        hdc,
                        fb_r.left,
                        fb_r.bottom - 1,
                        fb_r.right,
                        fb_r.bottom - 1,
                        self.palette.border,
                    );
                }
                self.find_bar
                    .paint_badge(hdc, &self.palette, &self.ui_fonts, metrics.dpi);
            }
        }

        if let Some(gr) = self.bookmark_gutter_rect() {
            if rects_intersect(&dirty, &gr) {
                crate::win32::bookmarks_ui::paint_bookmark_gutter(hdc, gr, self.editor, self);
            }
        }

        let loading_label = self.loader.loading_label();
        if let Some(rr) = self.reader_rect().filter(|r| rects_intersect(&dirty, r)) {
            let query = if self.find_bar.visible {
                self.find_bar.query()
            } else {
                String::new()
            };
            let palette = self.palette;
            if self.parity.compare.is_active() {
                crate::win32::compare_ui::refresh_secondary_pane(self);
                let doc_gen = self.parity.compare.cached_left_gen
                    ^ self.parity.compare.cached_right_gen.rotate_left(17);
                let opts = ReaderPaintOpts {
                    doc_gen,
                    zoom_percent: self.settings.zoom_percent,
                    find_query: &query,
                    loading_label: loading_label.as_deref(),
                    fonts: &self.reader_fonts,
                    metrics: &metrics,
                    doc_path: None,
                };
                if let Some(ref doc) = self.parity.compare.cached_doc {
                    paint_reader_view(
                        hdc,
                        rr,
                        doc,
                        &mut self.tabs[self.active].reader,
                        &palette,
                        &opts,
                    );
                }
            } else {
                let tab = &mut self.tabs[self.active];
                let _ = tab.ensure_doc();
                let opts = ReaderPaintOpts {
                    doc_gen: tab.doc_gen,
                    zoom_percent: self.settings.zoom_percent,
                    find_query: &query,
                    loading_label: loading_label.as_deref(),
                    fonts: &self.reader_fonts,
                    metrics: &metrics,
                    doc_path: tab.path.as_deref(),
                };
                if let Some(ref doc) = tab.doc {
                    paint_reader_view(hdc, rr, doc, &mut tab.reader, &palette, &opts);
                }
            }
        }

        if let Some(div_r) = self
            .split_divider_rect()
            .filter(|r| rects_intersect(&dirty, r))
        {
            let bg_color = if self.split_dragging || self.split_hover {
                self.palette.hover_bg
            } else {
                self.palette.surface_bg
            };
            unsafe {
                crate::win32::fluent_draw::fill_solid_rect(hdc, &div_r, bg_color);
                let cx = (div_r.left + div_r.right) / 2;
                crate::win32::fluent_draw::draw_line_color(
                    hdc,
                    cx,
                    div_r.top,
                    cx,
                    div_r.bottom,
                    self.palette.border,
                );
            }
            if self.split_dragging || self.split_hover {
                let grip_w = scale_dp(2, self.dpi).max(2);
                let grip_h = scale_dp(36, self.dpi).min((div_r.bottom - div_r.top) / 2);
                let cx = (div_r.left + div_r.right) / 2;
                let cy = (div_r.top + div_r.bottom) / 2;
                let grip_r = RECT {
                    left: cx - grip_w / 2,
                    top: cy - grip_h / 2,
                    right: cx - grip_w / 2 + grip_w,
                    bottom: cy - grip_h / 2 + grip_h,
                };
                let grip_color = if self.split_dragging {
                    self.palette.accent
                } else {
                    self.palette.text_muted
                };
                fill_round_rect(hdc, grip_r, grip_color, (grip_w / 2).max(1));
            }
        }

        if let Some(or) = self.outline_rect().filter(|r| rects_intersect(&dirty, r)) {
            let palette = self.palette;
            if self.parity.workspace.show_files_sidebar {
                self.parity
                    .workspace
                    .paint(hdc, or, &palette, &self.ui_fonts, &metrics);
            } else {
                let mode = self.settings.reader_mode;
                let skip_parse = {
                    let tab = &mut self.tabs[self.active];
                    let skip = tab.format == DocFormat::PlainText
                        || (mode == ReaderMode::Source
                            && is_large_file(tab.text.len())
                            && tab.doc.is_none());
                    if !skip {
                        let _ = tab.ensure_doc();
                    }
                    skip
                };
                // Disjoint field borrow: zero per-frame `Vec<OutlineItem>` cloning during WM_PAINT.
                let entries: &[_] = if skip_parse {
                    &[]
                } else {
                    &self.tabs[self.active].outline
                };
                let active_line = if mode == ReaderMode::Source {
                    self.tabs[self.active].cursor_line
                } else {
                    self.tabs[self.active].reader.active_outline_line(entries)
                };
                let outline_ctx = OutlinePaintCtx {
                    entries,
                    active_source_line: active_line,
                    palette: &palette,
                    fonts: &self.ui_fonts,
                    metrics: &metrics,
                };
                paint_outline_bar(hdc, or, &mut self.outline_bar, &outline_ctx);
            }
        }

        if let Some(sb_r) = self
            .status_bar_rect()
            .filter(|r| rects_intersect(&dirty, r))
        {
            let tab = self.tab();
            let mc_summary = self.parity.multi_cursor.status_summary();
            let notice = if let Some(ref lbl) = loading_label {
                Some((lbl.as_str(), StatusNoticeKind::Loading))
            } else if let Some(ref n) = self.status_notice {
                let kind = if n.warning {
                    StatusNoticeKind::Warning
                } else {
                    StatusNoticeKind::Info
                };
                Some((n.text.as_str(), kind))
            } else if let Some(ref mc) = mc_summary {
                Some((mc.as_str(), StatusNoticeKind::Info))
            } else {
                self.selection_hint
                    .as_deref()
                    .map(|h| (h, StatusNoticeKind::Info))
            };
            let info = StatusInfo {
                line: tab.cursor_line,
                col: tab.cursor_col,
                stats: tab.stats,
                zoom_percent: self.settings.zoom_percent,
                eol: tab.line_ending,
                encoding: tab.encoding,
                badge: tab.format.badge(),
                auto_save: self.settings.auto_save,
                follow_tail: tab.follow_tail,
                read_only: tab.read_only,
                notice,
            };
            paint_status_bar(hdc, sb_r, &self.palette, &self.ui_fonts, &metrics, &info);
        }

        unsafe {
            EndPaint(self.hwnd, &ps);
        }
    }
}
