//! Paint and pointer-click handlers for `AppState` (tab bar, reader view, outline sidebar,
//! status bar, CVE-2026-20841-guarded links, and interactive task checkboxes).

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, EndPaint, FillRect, PAINTSTRUCT};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

use notezero::core::encoding::cursor_line_col;
use notezero::core::reader::{extract_outline, toggle_task_line};
use notezero::core::security::is_safe_link;
use notezero::core::settings::ReaderMode;

use crate::win32::app::{AppState, LARGE_FILE_THRESHOLD};
use crate::win32::menu::{paint_status_bar, StatusInfo, STATUS_BAR_HEIGHT};
use crate::win32::outline_bar::paint_outline_bar;
use crate::win32::reader_view::{paint_reader_view, ReaderHit, ReaderPaintOpts};
use crate::win32::tab_bar::{hit_test_tab_bar, paint_tab_bar, TabHit, TabSummary, TAB_BAR_HEIGHT};
use crate::win32::to_wide;

impl AppState {
    pub(crate) fn handle_paint(&mut self) {
        let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
        let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
        let cr = self.client_rect();

        let tab_summaries: Vec<TabSummary> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| TabSummary {
                title: t.title.clone(),
                badge: t.format.badge(),
                dirty: t.dirty,
                active: i == self.active,
            })
            .collect();
        paint_tab_bar(
            hdc,
            RECT {
                left: cr.left,
                top: cr.top,
                right: cr.right,
                bottom: TAB_BAR_HEIGHT,
            },
            &tab_summaries,
            self.settings.reader_mode,
            self.settings.show_outline,
            &self.palette,
        );

        if self.find_bar.visible {
            let fb_r = RECT {
                left: cr.left,
                top: TAB_BAR_HEIGHT,
                right: cr.right,
                bottom: TAB_BAR_HEIGHT + self.find_bar.height(),
            };
            unsafe {
                FillRect(hdc, &fb_r, self.surface_brush);
            }
        }

        if let Some(rr) = self.reader_rect() {
            let query = if self.find_bar.visible {
                self.find_bar.query()
            } else {
                String::new()
            };
            let palette = self.palette;
            let opts = ReaderPaintOpts {
                zoom_percent: self.settings.zoom_percent,
                dpi: self.window_dpi(),
                find_query: &query,
            };
            let tab = &mut self.tabs[self.active];
            let _ = tab.ensure_doc();
            if let Some(ref doc) = tab.doc {
                paint_reader_view(hdc, rr, doc, &mut tab.reader, &palette, &opts);
            }
        }

        if let Some(or) = self.outline_rect() {
            let palette = self.palette;
            let mode = self.settings.reader_mode;
            let (entries, active_line) = {
                let tab = &mut self.tabs[self.active];
                let entries = extract_outline(tab.ensure_doc());
                let active_ln = if mode == ReaderMode::Source {
                    cursor_line_col(&tab.text, tab.cursor_byte).0
                } else {
                    tab.reader.active_outline_line(&entries)
                };
                (entries, active_ln)
            };
            paint_outline_bar(
                hdc,
                or,
                &entries,
                active_line,
                &mut self.outline_bar,
                &palette,
            );
        }

        if self.settings.status_bar {
            let sb_r = RECT {
                left: cr.left,
                top: (cr.bottom - STATUS_BAR_HEIGHT).max(0),
                right: cr.right,
                bottom: cr.bottom,
            };
            let tab = self.tab();
            let (line, col) = cursor_line_col(&tab.text, tab.cursor_byte);
            let info = StatusInfo {
                line,
                col,
                stats: tab.stats,
                zoom_percent: self.settings.zoom_percent,
                eol: tab.line_ending,
                encoding: tab.encoding,
                badge: tab.format.badge(),
                notice: self
                    .status_notice
                    .as_ref()
                    .map(|n| (n.text.as_str(), n.warning)),
            };
            paint_status_bar(hdc, sb_r, &self.palette, &info);
        }

        unsafe {
            EndPaint(self.hwnd, &ps);
        }
    }

    pub(crate) fn handle_click(&mut self, x: i32, y: i32) {
        self.status_notice = None;
        let cr = self.client_rect();
        let tab_rect = RECT {
            left: cr.left,
            top: cr.top,
            right: cr.right,
            bottom: TAB_BAR_HEIGHT,
        };
        match hit_test_tab_bar(tab_rect, self.tabs.len(), x, y) {
            TabHit::ToggleOutline => {
                self.toggle_outline();
                return;
            }
            TabHit::CopyRichText => {
                self.copy_rich_text();
                return;
            }
            TabHit::SelectTab(i) => {
                self.select_tab(i);
                return;
            }
            TabHit::CloseTab(i) => {
                self.close_tab(i);
                return;
            }
            TabHit::NewTab => {
                self.new_tab();
                return;
            }
            TabHit::SetMode(m) => {
                self.set_reader_mode(m);
                return;
            }
            TabHit::None => {}
        }

        if let Some(line) = self.outline_bar.hit_test(x, y) {
            self.jump_to_source_line(line);
            return;
        }

        if let Some(hit) = self.tab().reader.hit_test(x, y) {
            match hit {
                ReaderHit::Link(url) => {
                    if is_safe_link(&url) {
                        let verb = to_wide("open");
                        let target = to_wide(&url);
                        unsafe {
                            ShellExecuteW(
                                self.hwnd,
                                verb.as_ptr(),
                                target.as_ptr(),
                                std::ptr::null(),
                                std::ptr::null(),
                                SW_SHOW,
                            );
                        }
                    }
                }
                ReaderHit::TaskCheckbox(line_1based) => {
                    if let Some(updated) = toggle_task_line(&self.tab().text, line_1based) {
                        let parse_now = self.settings.reader_mode != ReaderMode::Source;
                        let saved_scroll = self.tab().reader.scroll_y;
                        let tab = self.tab_mut();
                        tab.text = updated.clone();
                        tab.dirty = true;
                        if tab.text.len() <= LARGE_FILE_THRESHOLD {
                            tab.undo.push(updated);
                        }
                        tab.reparse(parse_now);
                        tab.reader.scroll_y = saved_scroll;
                        self.session_dirty = true;
                        self.load_active_tab_into_editor();
                        self.invalidate();
                    }
                }
            }
        }
    }
}
