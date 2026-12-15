//! Paint, hover/pressed tracking, cursor feedback (`IDC_HAND`), tooltips, and pointer-click
//! handlers for `AppState` (tab bar, Fluent 2 Command Bar, outline sidebar, reader view,
//! status bar, CVE-2026-20841-guarded links, and interactive task checkboxes).

use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, ScreenToClient, PAINTSTRUCT,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, LoadCursorW, SetCursor, HTCLIENT, IDC_HAND, SW_SHOW,
};

use notezero::core::encoding::cursor_line_col;
use notezero::core::reader::{extract_outline, toggle_task_line};
use notezero::core::security::is_safe_link;
use notezero::core::settings::ReaderMode;

use crate::win32::app::{AppState, LARGE_FILE_THRESHOLD};
use crate::win32::command_bar::{
    command_bar_tooltip, hit_test_command_bar, menu_anchor_screen_point, paint_command_bar,
    CommandBarHit,
};
use crate::win32::menu::{paint_status_bar, show_popup_menu, StatusInfo};
use crate::win32::outline_bar::{paint_outline_bar, OutlinePaintCtx};
use crate::win32::reader_view::{paint_reader_view, ReaderHit, ReaderPaintOpts};
use crate::win32::tab_bar::{
    hit_test_tab_bar, paint_tab_bar, tab_bar_tooltip, TabBarPaintCtx, TabHit, TabSummary,
};
use crate::win32::{to_wide, IDM_EDIT_SETTINGS};

impl AppState {
    fn tab_summaries(&self) -> Vec<TabSummary> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, t)| TabSummary {
                title: t.title.clone(),
                badge: t.format.badge(),
                dirty: t.dirty,
                active: i == self.active,
            })
            .collect()
    }

    pub(crate) fn handle_paint(&mut self) {
        let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
        let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
        let cr = self.client_rect();
        let tab_r = self.tab_bar_rect();
        let cmd_r = self.command_bar_rect();
        let metrics = self.metrics;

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

        paint_command_bar(
            hdc,
            cmd_r,
            &self.command_bar,
            &self.palette,
            &self.ui_fonts,
            &metrics,
        );

        if self.find_bar.visible {
            let fb_top = cmd_r.bottom;
            let fb_r = RECT {
                left: cr.left,
                top: fb_top,
                right: cr.right,
                bottom: fb_top + self.find_bar.height(&metrics),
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
                find_query: &query,
                fonts: &self.reader_fonts,
                metrics: &metrics,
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
            let outline_ctx = OutlinePaintCtx {
                entries: &entries,
                active_source_line: active_line,
                palette: &palette,
                fonts: &self.ui_fonts,
                metrics: &metrics,
            };
            paint_outline_bar(hdc, or, &mut self.outline_bar, &outline_ctx);
        }

        if let Some(sb_r) = self.status_bar_rect() {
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
            paint_status_bar(hdc, sb_r, &self.palette, &self.ui_fonts, &metrics, &info);
        }

        unsafe {
            EndPaint(self.hwnd, &ps);
        }
    }

    pub(crate) fn handle_mouse_move(&mut self, x: i32, y: i32) {
        if !self.hover_tracking {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                TrackMouseEvent(&mut tme);
            }
            self.hover_tracking = true;
        }

        let tab_r = self.tab_bar_rect();
        let cmd_r = self.command_bar_rect();
        let next_tab_hover = hit_test_tab_bar(
            tab_r,
            self.tabs.len(),
            self.tab_bar.scroll_offset,
            &self.metrics,
            x,
            y,
        );
        let next_cmd_hover = hit_test_command_bar(cmd_r, &self.metrics, x, y);
        let next_outline_hover = self.outline_bar.hit_test(x, y);

        let changed = next_tab_hover != self.tab_bar.hover
            || next_cmd_hover != self.command_bar.hover
            || next_outline_hover != self.outline_bar.hovered_line;

        self.tab_bar.hover = next_tab_hover;
        self.command_bar.hover = next_cmd_hover;
        self.outline_bar.hovered_line = next_outline_hover;

        if next_tab_hover != TabHit::None {
            let summaries = self.tab_summaries();
            self.update_tooltip(tab_bar_tooltip(next_tab_hover, &summaries));
        } else if next_cmd_hover != CommandBarHit::None {
            self.update_tooltip(command_bar_tooltip(next_cmd_hover).map(str::to_owned));
        } else {
            self.update_tooltip(None);
        }

        if changed {
            self.invalidate();
        }
    }

    pub(crate) fn handle_mouse_leave(&mut self) {
        self.hover_tracking = false;
        let changed = self.tab_bar.hover != TabHit::None
            || self.tab_bar.pressed != TabHit::None
            || self.command_bar.hover != CommandBarHit::None
            || self.command_bar.pressed != CommandBarHit::None
            || self.outline_bar.hovered_line.is_some();
        self.tab_bar.hover = TabHit::None;
        self.tab_bar.pressed = TabHit::None;
        self.command_bar.hover = CommandBarHit::None;
        self.command_bar.pressed = CommandBarHit::None;
        self.outline_bar.hovered_line = None;
        self.update_tooltip(None);
        if changed {
            self.invalidate();
        }
    }

    pub(crate) fn handle_set_cursor(&self, lparam: LPARAM) -> bool {
        let hit_test = (lparam & 0xFFFF) as u32;
        if hit_test != HTCLIENT {
            return false;
        }
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            if GetCursorPos(&mut pt) == 0 {
                return false;
            }
            ScreenToClient(self.hwnd, &mut pt);
        }
        let over_chrome = self.tab_bar.hover != TabHit::None
            || self.command_bar.hover != CommandBarHit::None
            || self.outline_bar.hovered_line.is_some()
            || self.tab().reader.hit_test(pt.x, pt.y).is_some();
        if over_chrome {
            unsafe {
                let hand = LoadCursorW(std::ptr::null_mut(), IDC_HAND);
                SetCursor(hand);
            }
            return true;
        }
        false
    }

    pub(crate) fn handle_mouse_down(&mut self, x: i32, y: i32) {
        self.status_notice = None;
        let tab_r = self.tab_bar_rect();
        let tab_hit = hit_test_tab_bar(
            tab_r,
            self.tabs.len(),
            self.tab_bar.scroll_offset,
            &self.metrics,
            x,
            y,
        );
        if tab_hit != TabHit::None {
            self.tab_bar.pressed = tab_hit;
            self.invalidate();
            return;
        }
        let cmd_r = self.command_bar_rect();
        let cmd_hit = hit_test_command_bar(cmd_r, &self.metrics, x, y);
        if cmd_hit != CommandBarHit::None {
            self.command_bar.pressed = cmd_hit;
            self.invalidate();
            // Open native popup menu immediately on press for snappy Fluent feel
            if let CommandBarHit::Menu(which) = cmd_hit {
                self.refresh_menus();
                let anchor = menu_anchor_screen_point(self.hwnd, cmd_r, &self.metrics, which);
                let hmenu = self.popup_menus.for_command_menu(which);
                show_popup_menu(self.hwnd, hmenu, anchor);
                self.command_bar.pressed = CommandBarHit::None;
                self.invalidate();
            }
            return;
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

    pub(crate) fn handle_mouse_up(&mut self, x: i32, y: i32) {
        let prev_tab = self.tab_bar.pressed;
        let prev_cmd = self.command_bar.pressed;
        self.tab_bar.pressed = TabHit::None;
        self.command_bar.pressed = CommandBarHit::None;

        if prev_tab != TabHit::None {
            let tab_r = self.tab_bar_rect();
            let hit = hit_test_tab_bar(
                tab_r,
                self.tabs.len(),
                self.tab_bar.scroll_offset,
                &self.metrics,
                x,
                y,
            );
            if hit == prev_tab {
                match hit {
                    TabHit::ToggleOutline => self.toggle_outline(),
                    TabHit::CopyRichText => self.copy_rich_text(),
                    TabHit::ScrollLeft => {
                        let count = self.tabs.len();
                        self.tab_bar.scroll_by(-1, count);
                    }
                    TabHit::ScrollRight => {
                        let count = self.tabs.len();
                        self.tab_bar.scroll_by(1, count);
                    }
                    TabHit::SelectTab(i) => self.select_tab(i),
                    TabHit::CloseTab(i) => {
                        self.close_tab(i);
                    }
                    TabHit::NewTab => self.new_tab(),
                    TabHit::SetMode(m) => self.set_reader_mode(m),
                    TabHit::None => {}
                }
            }
            self.invalidate();
            return;
        }

        if prev_cmd == CommandBarHit::Settings {
            let cmd_r = self.command_bar_rect();
            if hit_test_command_bar(cmd_r, &self.metrics, x, y) == CommandBarHit::Settings {
                self.handle_command(IDM_EDIT_SETTINGS, 0);
            }
            self.invalidate();
        }
    }
}
