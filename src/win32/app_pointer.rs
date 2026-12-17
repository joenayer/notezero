//! Pointer, hover/pressed tracking, cursor feedback (`IDC_HAND` / `IDC_SIZEWE`), native tooltips
//! (including Reader View URL previews & Copy pill hints), scrollbar/split-divider dragging,
//! CVE-2026-20841-guarded link activation, and interactive task checkboxes for `AppState`.

use windows_sys::Win32::Foundation::{LPARAM, POINT};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, LoadCursorW, SetCursor, HTCLIENT, IDC_HAND, IDC_SIZEWE, SW_SHOW,
};

use notezero::core::agent_tools::{
    format_copy_code_notice, format_copy_code_tooltip, format_reader_link_tooltip,
};
use notezero::core::design_tokens::scale_dp;
use notezero::core::reader::toggle_task_line;
use notezero::core::security::is_safe_link;
use notezero::core::settings::ReaderMode;

use crate::win32::app::{AppState, StatusNotice, LARGE_FILE_THRESHOLD};
use crate::win32::command_bar::{
    command_bar_tooltip, hit_test_command_bar, menu_anchor_screen_point, CommandBarHit, CommandMenu,
};
use crate::win32::commands_file::copy_text_to_clipboard;
use crate::win32::menu::show_popup_menu;
use crate::win32::parity_features::{mark_content_edited, sync_reader_to_editor};
use crate::win32::reader_state::ScrollbarHit;
use crate::win32::reader_view::ReaderHit;
use crate::win32::tab_bar::{hit_test_tab_bar, tab_bar_tooltip, visible_tab_slots, TabHit};
use crate::win32::text_actions::{open_tab_in_new_window, show_tab_context_menu};
use crate::win32::{to_wide, IDM_EDIT_SETTINGS};

impl AppState {
    fn hit_split_divider(&self, x: i32, y: i32) -> bool {
        let Some(div_r) = self.split_divider_rect() else {
            return false;
        };
        let slop = scale_dp(2, self.dpi);
        x >= div_r.left - slop && x < div_r.right + slop && y >= div_r.top && y < div_r.bottom
    }

    pub(crate) fn handle_mouse_move(&mut self, x: i32, y: i32) {
        if let Some((drag_idx, start_x, _start_y)) = self.tab_bar.drag_tab {
            let tab_r = self.tab_bar_rect();
            let tear_margin = scale_dp(32, self.dpi);
            let outside_v = y > tab_r.bottom + tear_margin || y < tab_r.top - tear_margin;
            if outside_v != self.tab_bar.drag_tear_off {
                self.tab_bar.drag_tear_off = outside_v;
                self.status_notice = if outside_v {
                    Some(StatusNotice::info("Release to open tab in a new window"))
                } else {
                    None
                };
                self.invalidate();
            }
            if !outside_v && (x - start_x).abs() > scale_dp(12, self.dpi) {
                if let TabHit::SelectTab(target) = hit_test_tab_bar(
                    tab_r,
                    self.tabs.len(),
                    self.tab_bar.scroll_offset,
                    &self.metrics,
                    x,
                    (tab_r.top + tab_r.bottom) / 2,
                ) {
                    if target != drag_idx && target < self.tabs.len() && drag_idx < self.tabs.len()
                    {
                        self.tabs.swap(drag_idx, target);
                        self.active = target;
                        self.tab_bar.drag_tab = Some((target, x, y));
                        self.invalidate();
                    }
                }
            }
            return;
        }
        if self.split_dragging {
            let area = self.main_pane_rect();
            let w = (area.right - area.left).max(1);
            let next = ((x - area.left) as f32 / w as f32).clamp(0.25, 0.75);
            if (next - self.split_ratio).abs() > 0.001 {
                self.split_ratio = next;
                self.layout_children();
                self.invalidate();
            }
            return;
        }
        if self.outline_bar.scrollbar_dragging {
            if let Some(or) = self.outline_rect() {
                let desired_top = y - self.outline_bar.scrollbar_drag_offset;
                let metrics = self.metrics;
                self.outline_bar.scroll_to_thumb_top(
                    desired_top,
                    (or.bottom - or.top).max(1),
                    &metrics,
                );
                self.invalidate();
            }
            return;
        }
        if self.tab().reader.scrollbar_dragging {
            if let Some(rr) = self.reader_rect() {
                let desired_top = y - self.tab().reader.scrollbar_drag_offset;
                self.tab_mut()
                    .reader
                    .scroll_to_thumb_top(desired_top, (rr.bottom - rr.top).max(1));
                sync_reader_to_editor(self);
                self.invalidate();
            }
            return;
        }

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
        let next_outline_sb = self.outline_bar.hit_test_scrollbar(x, y) != ScrollbarHit::None;
        let next_outline_hover = if next_outline_sb {
            None
        } else {
            self.outline_bar.hit_test(x, y)
        };
        let next_reader_sb = self.tab().reader.hit_test_scrollbar(x, y) != ScrollbarHit::None;
        let next_split_hover = self.hit_split_divider(x, y);

        let changed = next_tab_hover != self.tab_bar.hover
            || next_cmd_hover != self.command_bar.hover
            || next_outline_hover != self.outline_bar.hovered_line
            || next_outline_sb != self.outline_bar.scrollbar_hovered
            || next_reader_sb != self.tab().reader.scrollbar_hovered
            || next_split_hover != self.split_hover;

        self.tab_bar.hover = next_tab_hover;
        self.command_bar.hover = next_cmd_hover;
        self.outline_bar.hovered_line = next_outline_hover;
        self.outline_bar.scrollbar_hovered = next_outline_sb;
        self.tab_mut().reader.scrollbar_hovered = next_reader_sb;
        self.split_hover = next_split_hover;

        if next_tab_hover != TabHit::None {
            let summaries = self.tab_summaries();
            self.update_tooltip(tab_bar_tooltip(next_tab_hover, &summaries));
        } else if next_cmd_hover != CommandBarHit::None {
            self.update_tooltip(command_bar_tooltip(next_cmd_hover).map(str::to_owned));
        } else if let Some(hit) = self.tab().reader.hit_test(x, y) {
            let tip = match hit {
                ReaderHit::Link(url) => format_reader_link_tooltip(&url),
                ReaderHit::CopyCode { lang, .. } => format_copy_code_tooltip(&lang),
                ReaderHit::TaskCheckbox(_) => "Toggle task checkbox".to_owned(),
                ReaderHit::SecretPill { .. } => "Click to copy or reveal secret".to_owned(),
            };
            self.update_tooltip(Some(tip));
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
            || self.outline_bar.hovered_line.is_some()
            || self.outline_bar.scrollbar_hovered
            || self.tab().reader.scrollbar_hovered
            || self.split_hover;
        self.tab_bar.hover = TabHit::None;
        self.tab_bar.pressed = TabHit::None;
        self.command_bar.hover = CommandBarHit::None;
        self.command_bar.pressed = CommandBarHit::None;
        self.outline_bar.hovered_line = None;
        self.outline_bar.scrollbar_hovered = false;
        self.tab_mut().reader.scrollbar_hovered = false;
        self.split_hover = false;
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
        if self.split_dragging || self.split_hover {
            unsafe {
                let resize = LoadCursorW(std::ptr::null_mut(), IDC_SIZEWE);
                SetCursor(resize);
            }
            return true;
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
            || self.outline_bar.scrollbar_hovered
            || self.tab().reader.scrollbar_hovered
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

    pub(crate) fn handle_mouse_double_click(&mut self, x: i32, y: i32) {
        if self.hit_split_divider(x, y) {
            self.split_ratio = 0.5;
            self.layout_children();
            self.invalidate();
        }
    }

    pub(crate) fn handle_capture_changed(&mut self) {
        let was_dragging = self.split_dragging
            || self.tab_bar.drag_tab.is_some()
            || self.outline_bar.scrollbar_dragging
            || self.tab().reader.scrollbar_dragging;
        self.split_dragging = false;
        self.tab_bar.drag_tab = None;
        self.tab_bar.drag_tear_off = false;
        self.outline_bar.scrollbar_dragging = false;
        self.tab_mut().reader.scrollbar_dragging = false;
        if was_dragging {
            self.invalidate();
        }
    }

    pub(crate) fn open_command_menu(&mut self, which: CommandMenu) {
        let cmd_r = self.command_bar_rect();
        self.command_bar.pressed = CommandBarHit::Menu(which);
        self.invalidate();
        self.refresh_menus();
        let anchor = menu_anchor_screen_point(self.hwnd, cmd_r, &self.metrics, which);
        let hmenu = self.popup_menus.for_command_menu(which);
        show_popup_menu(self.hwnd, hmenu, anchor);
        self.command_bar.pressed = CommandBarHit::None;
        self.invalidate();
    }

    pub(crate) fn handle_mouse_down(&mut self, x: i32, y: i32) {
        self.status_notice = None;
        if self.hit_split_divider(x, y) {
            self.split_dragging = true;
            unsafe {
                SetCapture(self.hwnd);
            }
            self.invalidate();
            return;
        }

        match self.outline_bar.hit_test_scrollbar(x, y) {
            ScrollbarHit::Thumb => {
                if let Some(top) = self.outline_bar.thumb_top() {
                    self.outline_bar.scrollbar_dragging = true;
                    self.outline_bar.scrollbar_drag_offset = y - top;
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.invalidate();
                    return;
                }
            }
            ScrollbarHit::Track => {
                if let Some(or) = self.outline_rect() {
                    let half = self.outline_bar.thumb_height() / 2;
                    let metrics = self.metrics;
                    self.outline_bar.scroll_to_thumb_top(
                        y - half,
                        (or.bottom - or.top).max(1),
                        &metrics,
                    );
                    self.outline_bar.scrollbar_dragging = true;
                    self.outline_bar.scrollbar_drag_offset = half;
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.invalidate();
                    return;
                }
            }
            ScrollbarHit::None => {}
        }

        match self.tab().reader.hit_test_scrollbar(x, y) {
            ScrollbarHit::Thumb => {
                if let Some(top) = self.tab().reader.thumb_top() {
                    let r = &mut self.tab_mut().reader;
                    r.scrollbar_dragging = true;
                    r.scrollbar_drag_offset = y - top;
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.invalidate();
                    return;
                }
            }
            ScrollbarHit::Track => {
                if let Some(rr) = self.reader_rect() {
                    let half = self.tab().reader.thumb_height() / 2;
                    let r = &mut self.tab_mut().reader;
                    r.scroll_to_thumb_top(y - half, (rr.bottom - rr.top).max(1));
                    r.scrollbar_dragging = true;
                    r.scrollbar_drag_offset = half;
                    sync_reader_to_editor(self);
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.invalidate();
                    return;
                }
            }
            ScrollbarHit::None => {}
        }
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
            if let TabHit::SelectTab(i) = tab_hit {
                self.select_tab(i);
                self.tab_bar.drag_tab = Some((i, x, y));
                self.tab_bar.drag_tear_off = false;
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            self.invalidate();
            return;
        }
        let cmd_r = self.command_bar_rect();
        let cmd_hit = hit_test_command_bar(cmd_r, &self.metrics, x, y);
        if cmd_hit != CommandBarHit::None {
            if let CommandBarHit::Menu(which) = cmd_hit {
                self.open_command_menu(which);
            } else {
                self.command_bar.pressed = cmd_hit;
                self.invalidate();
            }
            return;
        }

        if self.parity.workspace.show_files_sidebar
            && crate::win32::workspace_ui::handle_workspace_click(self, x, y)
        {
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
                    } else {
                        self.status_notice = Some(StatusNotice::warn(
                            "Blocked untrusted link (CVE-2026-20841)",
                        ));
                        self.invalidate();
                    }
                }
                ReaderHit::TaskCheckbox(line_1based) => {
                    if self.tab().read_only {
                        self.status_notice = Some(StatusNotice::warn("Document is read-only"));
                        self.invalidate();
                        return;
                    }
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
                        mark_content_edited(self);
                        self.load_active_tab_into_editor();
                        self.invalidate();
                    }
                }
                ReaderHit::CopyCode { code, lang } => {
                    if copy_text_to_clipboard(self.hwnd, &code) {
                        self.status_notice =
                            Some(StatusNotice::info(format_copy_code_notice(&code, &lang)));
                    } else {
                        self.status_notice = Some(StatusNotice::warn("Clipboard busy — try again"));
                    }
                    self.invalidate();
                }
                ReaderHit::SecretPill { id, raw } => {
                    crate::win32::secret_ui::handle_secret_pill_click(self, id, &raw, x, y);
                }
            }
        }
    }

    /// Records the tab pressed on `WM_MBUTTONDOWN` so accidental drag-releases do not close tabs.
    pub(crate) fn handle_middle_down(&mut self, x: i32, y: i32) {
        let tab_r = self.tab_bar_rect();
        self.tab_bar.middle_pressed = hit_test_tab_bar(
            tab_r,
            self.tabs.len(),
            self.tab_bar.scroll_offset,
            &self.metrics,
            x,
            y,
        );
    }

    /// Middle-clicking any tab in the Fluent tab bar closes that tab only when press & release match.
    pub(crate) fn handle_middle_click(&mut self, x: i32, y: i32) {
        let pressed = std::mem::take(&mut self.tab_bar.middle_pressed);
        let tab_r = self.tab_bar_rect();
        let hit = hit_test_tab_bar(
            tab_r,
            self.tabs.len(),
            self.tab_bar.scroll_offset,
            &self.metrics,
            x,
            y,
        );
        let pressed_idx = match pressed {
            TabHit::SelectTab(i) | TabHit::CloseTab(i) => Some(i),
            _ => None,
        };
        let hit_idx = match hit {
            TabHit::SelectTab(i) | TabHit::CloseTab(i) => Some(i),
            _ => None,
        };
        if let (Some(p), Some(h)) = (pressed_idx, hit_idx) {
            if p == h {
                self.close_tab(h);
            }
        }
    }

    /// Right-clicking a tab opens its context menu (Close Others, Copy Path, Open Folder).
    pub(crate) fn handle_right_click(&mut self, x: i32, y: i32) {
        let tab_r = self.tab_bar_rect();
        if let TabHit::SelectTab(idx) | TabHit::CloseTab(idx) = hit_test_tab_bar(
            tab_r,
            self.tabs.len(),
            self.tab_bar.scroll_offset,
            &self.metrics,
            x,
            y,
        ) {
            show_tab_context_menu(self, idx, x, y);
        }
    }

    pub(crate) fn handle_mouse_up(&mut self, x: i32, y: i32) {
        if let Some((drag_idx, _, _)) = self.tab_bar.drag_tab.take() {
            let tear_off = self.tab_bar.drag_tear_off;
            self.tab_bar.drag_tear_off = false;
            self.tab_bar.pressed = TabHit::None;
            unsafe {
                ReleaseCapture();
            }
            if tear_off {
                self.status_notice = None;
                open_tab_in_new_window(self, drag_idx);
            }
            self.invalidate();
            return;
        }
        if self.split_dragging
            || self.outline_bar.scrollbar_dragging
            || self.tab().reader.scrollbar_dragging
        {
            self.split_dragging = false;
            self.outline_bar.scrollbar_dragging = false;
            self.tab_mut().reader.scrollbar_dragging = false;
            unsafe {
                ReleaseCapture();
            }
            self.invalidate();
            return;
        }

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
                        let slots = visible_tab_slots(tab_r, count, &self.metrics);
                        self.tab_bar.scroll_by(-1, slots, count);
                    }
                    TabHit::ScrollRight => {
                        let count = self.tabs.len();
                        let slots = visible_tab_slots(tab_r, count, &self.metrics);
                        self.tab_bar.scroll_by(1, slots, count);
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
