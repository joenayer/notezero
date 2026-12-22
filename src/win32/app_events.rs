//! Win32 window procedure (`wnd_proc`) dispatching DPI changes, live OS theme/accent
//! updates, min window sizing, mouse/hover/wheel events, timers, and clean shutdown.

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, InvalidateRect, ScreenToClient, SetBkColor, SetTextColor, HDC,
};
use windows_sys::Win32::UI::Controls::{
    EM_GETFIRSTVISIBLELINE, EM_GETMODIFY, EM_GETSEL, EM_LINESCROLL, EM_REPLACESEL, EM_SETMODIFY,
    EM_SETSEL, WM_MOUSELEAVE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, SetFocus, VK_DOWN, VK_END, VK_ESCAPE, VK_F6, VK_HOME, VK_NEXT, VK_PRIOR, VK_UP,
};
use windows_sys::Win32::UI::Shell::HDROP;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
    KillTimer, PostQuitMessage, SendMessageW, SetWindowLongPtrW, GWLP_USERDATA, MINMAXINFO,
    SC_KEYMENU, WM_ACTIVATEAPP, WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND, WM_COPYDATA,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS,
    WM_SETREDRAW, WM_SETTINGCHANGE, WM_SIZE, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_THEMECHANGED,
    WM_TIMER,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::settings::{step_zoom, ReaderMode};

use crate::win32::app::{
    AppState, StatusNotice, TIMER_CARET_SYNC, TIMER_FILE_WATCH, TIMER_HYDRATE_EDITOR,
    TIMER_LARGE_EDIT_SYNC,
};
use crate::win32::async_load::{TIMER_LOAD_ANIM, WM_APP_FILE_LOADED};
use crate::win32::command_bar::menu_for_mnemonic_vk;
use crate::win32::dialogs::{prompt_save_changes, save_settings, SaveChoice};
use crate::win32::file_watch::check_active_tab_external_change;
use crate::win32::large_file::{fast_utf16_crlf_nul, next_chunk_end, HYDRATE_CHUNK_BYTES};
use crate::win32::parity_features::{
    flush_recovery_now, on_auto_save_timer, on_recovery_timer, sync_editor_to_reader,
    sync_reader_to_editor, TIMER_AUTO_SAVE, TIMER_RECOVERY,
};
use crate::win32::session_io::save_session_journal;
use crate::win32::single_instance::decode_copydata_files;
use crate::win32::tab_bar::visible_tab_slots;

pub(crate) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut AppState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };

    match msg {
        WM_GETMINMAXINFO => {
            if lparam != 0 {
                let mmi = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                mmi.ptMinTrackSize.x = state.metrics.min_window_w;
                mmi.ptMinTrackSize.y = state.metrics.min_window_h;
            }
            0
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            let suggested = if lparam != 0 {
                Some(unsafe { *(lparam as *const RECT) })
            } else {
                None
            };
            state.handle_dpi_changed(new_dpi, suggested);
            0
        }
        WM_SETTINGCHANGE => {
            let reload = if lparam == 0 {
                true
            } else {
                let p = lparam as *const u16;
                let mut len = 0usize;
                while len < 64 && unsafe { *p.add(len) } != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) });
                s.eq_ignore_ascii_case("ImmersiveColorSet")
            };
            if reload {
                state.refresh_theme_from_settings();
            }
            state.loader.refresh_reduced_motion();
            0
        }
        WM_THEMECHANGED => {
            state.refresh_theme_from_settings();
            0
        }
        WM_SIZE => {
            state.layout_children();
            state.invalidate();
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            state.handle_paint();
            0
        }
        WM_COMMAND => {
            let cmd_id = wparam & 0xFFFF;
            let notify = ((wparam >> 16) & 0xFFFF) as u16;
            state.handle_command(cmd_id, notify);
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_mouse_move(x, y);
            0
        }
        WM_MOUSELEAVE => {
            state.handle_mouse_leave();
            0
        }
        WM_SETCURSOR => {
            if state.handle_set_cursor(lparam) {
                return 1;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_mouse_down(x, y);
            0
        }
        WM_LBUTTONDBLCLK => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_mouse_double_click(x, y);
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_mouse_up(x, y);
            0
        }
        WM_MBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_middle_down(x, y);
            0
        }
        WM_MBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_middle_click(x, y);
            0
        }
        WM_RBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            state.handle_right_click(x, y);
            0
        }
        WM_CAPTURECHANGED => {
            state.handle_capture_changed();
            0
        }
        WM_MOUSEWHEEL => {
            handle_mouse_wheel(hwnd, state, wparam, lparam);
            0
        }
        WM_SETFOCUS => {
            if !state.parity.modal_open
                && state.settings.reader_mode != ReaderMode::Reader
                && !state.editor.is_null()
                && (!state.find_bar.visible
                    || !state.find_bar.is_child_control(unsafe { GetFocus() }))
            {
                unsafe { SetFocus(state.editor) };
            }
            0
        }
        WM_KEYDOWN => {
            let vk = wparam as u16;
            if vk == VK_ESCAPE && state.find_bar.visible {
                state.find_bar.close();
                state.layout_children();
                state.invalidate();
                return 0;
            }
            if vk == VK_F6 {
                let focused = unsafe { GetFocus() };
                if focused == state.editor && state.reader_rect().is_some() {
                    unsafe {
                        SetFocus(hwnd);
                    }
                } else if state.settings.reader_mode != ReaderMode::Reader
                    && !state.editor.is_null()
                {
                    unsafe {
                        SetFocus(state.editor);
                    }
                } else {
                    unsafe {
                        SetFocus(hwnd);
                    }
                }
                return 0;
            }
            if state.reader_rect().is_some() {
                if let Some(rr) = state.reader_rect() {
                    let vh = (rr.bottom - rr.top).max(1);
                    let page = (vh - scale_dp(40, state.dpi)).max(scale_dp(40, state.dpi));
                    let line = scale_dp(36, state.dpi);
                    let handled = match vk {
                        VK_PRIOR => {
                            state.tab_mut().reader.scroll_by(-page, vh);
                            true
                        }
                        VK_NEXT => {
                            state.tab_mut().reader.scroll_by(page, vh);
                            true
                        }
                        VK_UP => {
                            state.tab_mut().reader.scroll_by(-line, vh);
                            true
                        }
                        VK_DOWN => {
                            state.tab_mut().reader.scroll_by(line, vh);
                            true
                        }
                        VK_HOME => {
                            state.tab_mut().reader.scroll_y = 0;
                            true
                        }
                        VK_END => {
                            let max_s = (state.tab().reader.content_height - vh).max(0);
                            state.tab_mut().reader.scroll_y = max_s;
                            true
                        }
                        _ => false,
                    };
                    if handled {
                        sync_reader_to_editor(state);
                        state.invalidate();
                        return 0;
                    }
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SYSKEYDOWN => {
            let alt_down = (lparam & (1 << 29)) != 0;
            if alt_down {
                if let Some(menu) = menu_for_mnemonic_vk(wparam as u16) {
                    state.open_command_menu(menu);
                    return 0;
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SYSCOMMAND => {
            if (wparam & 0xFFF0) == SC_KEYMENU as usize && lparam != 0 {
                if let Some(menu) = menu_for_mnemonic_vk(lparam as u16) {
                    state.open_command_menu(menu);
                    return 0;
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            unsafe {
                SetTextColor(hdc, state.palette.text_primary);
                SetBkColor(hdc, state.palette.window_bg);
            }
            state.editor_brush as LRESULT
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            let child = lparam as HWND;
            if state.find_bar.is_child_control(child) {
                unsafe {
                    SetTextColor(hdc, state.palette.text_primary);
                    SetBkColor(hdc, state.palette.surface_bg);
                }
                return state.surface_brush as LRESULT;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DROPFILES => {
            state.handle_drop_files(wparam as HDROP);
            0
        }
        WM_COPYDATA => {
            if let Some(paths) = decode_copydata_files(lparam) {
                for path in paths {
                    state.open_file_async(&path, None);
                }
                1
            } else {
                0
            }
        }
        WM_TIMER => {
            if wparam == TIMER_FILE_WATCH {
                check_active_tab_external_change(state);
            } else if wparam == TIMER_RECOVERY {
                on_recovery_timer(state);
            } else if wparam == TIMER_AUTO_SAVE {
                on_auto_save_timer(state);
            } else if wparam == TIMER_CARET_SYNC {
                let mut repaint_sb = state.poll_editor_caret();
                if let Some(ref notice) = state.status_notice {
                    let ttl_ms = if notice.warning { 6000 } else { 3500 };
                    if notice.created_at.elapsed().as_millis() >= ttl_ms {
                        state.status_notice = None;
                        repaint_sb = true;
                    }
                }
                if repaint_sb {
                    crate::win32::find_bar::refresh_badge(state);
                    for r in [state.status_bar_rect(), state.bookmark_gutter_rect()]
                        .into_iter()
                        .flatten()
                    {
                        unsafe { InvalidateRect(hwnd, &r, 0) };
                    }
                }
                sync_editor_to_reader(state);
            } else if wparam == TIMER_LARGE_EDIT_SYNC {
                unsafe {
                    KillTimer(hwnd, TIMER_LARGE_EDIT_SYNC);
                }
                state.sync_from_editor();
                crate::win32::find_bar::refresh_badge(state);
                if let Some(sb_r) = state.status_bar_rect() {
                    unsafe {
                        InvalidateRect(hwnd, &sb_r, 0);
                    }
                }
            } else if wparam == TIMER_HYDRATE_EDITOR {
                hydrate_editor_step(state);
            } else if wparam == TIMER_LOAD_ANIM {
                let frame = state.loader.tick_frame(hwnd);
                let cmd_r = state.command_bar_rect();
                unsafe {
                    InvalidateRect(hwnd, &cmd_r, 0);
                }
                if !frame.active || state.loader.is_loading() {
                    if let Some(sb_r) = state.status_bar_rect() {
                        unsafe {
                            InvalidateRect(hwnd, &sb_r, 0);
                        }
                    }
                }
            }
            0
        }
        WM_APP_FILE_LOADED => {
            state.handle_async_file_loaded(wparam);
            0
        }
        WM_ACTIVATEAPP => {
            if wparam != 0 {
                check_active_tab_external_change(state);
            } else {
                flush_recovery_now(state);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            handle_close(hwnd, state);
            0
        }
        WM_DESTROY => {
            unsafe {
                KillTimer(hwnd, TIMER_FILE_WATCH);
                KillTimer(hwnd, TIMER_RECOVERY);
                KillTimer(hwnd, TIMER_AUTO_SAVE);
                KillTimer(hwnd, TIMER_CARET_SYNC);
                KillTimer(hwnd, TIMER_LARGE_EDIT_SYNC);
                KillTimer(hwnd, TIMER_HYDRATE_EDITOR);
                KillTimer(hwnd, TIMER_LOAD_ANIM);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                let boxed = Box::from_raw(ptr);
                if !boxed.editor_font.is_null() {
                    DeleteObject(boxed.editor_font);
                }
                if !boxed.editor_brush.is_null() {
                    DeleteObject(boxed.editor_brush);
                }
                if !boxed.surface_brush.is_null() {
                    DeleteObject(boxed.surface_brush);
                }
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn handle_mouse_wheel(hwnd: HWND, state: &mut AppState, wparam: WPARAM, lparam: LPARAM) {
    let delta_i16 = ((wparam >> 16) & 0xFFFF) as i16;
    const MK_CONTROL_MASK: usize = 0x0008;
    if (wparam & MK_CONTROL_MASK) != 0 {
        let next = step_zoom(state.settings.zoom_percent, delta_i16);
        if next != state.settings.zoom_percent {
            state.settings.zoom_percent = next;
            state.rebuild_fonts_and_brushes();
            state.status_notice = Some(StatusNotice::info(format!("Zoom: {next}%")));
            state.invalidate();
        }
        return;
    }
    let delta = delta_i16 as i32;
    let step = -(delta / 120) * scale_dp(60, state.dpi);
    let mut pt = POINT {
        x: (lparam & 0xFFFF) as i16 as i32,
        y: ((lparam >> 16) & 0xFFFF) as i16 as i32,
    };
    unsafe {
        ScreenToClient(hwnd, &mut pt);
    }
    let tr = state.tab_bar_rect();
    if pt.x >= tr.left && pt.x < tr.right && pt.y >= tr.top && pt.y < tr.bottom {
        let count = state.tabs.len();
        let slots = visible_tab_slots(tr, count, &state.metrics);
        if count > slots {
            let dir = if delta > 0 { -1 } else { 1 };
            if state.tab_bar.scroll_by(dir, slots, count) {
                state.invalidate();
            }
        }
        return;
    }
    if let Some(or) = state.outline_rect() {
        if pt.x >= or.left && pt.x < or.right && pt.y >= or.top && pt.y < or.bottom {
            let metrics = state.metrics;
            if state.parity.workspace.show_files_sidebar {
                state
                    .parity
                    .workspace
                    .scroll_by(step / 2, (or.bottom - or.top).max(1), &metrics);
            } else {
                state
                    .outline_bar
                    .scroll_by(step / 2, (or.bottom - or.top).max(1), &metrics);
            }
            state.invalidate();
            return;
        }
    }
    if let Some(rr) = state.reader_rect() {
        let vh = (rr.bottom - rr.top).max(1);
        state.tab_mut().reader.scroll_by(step, vh);
        sync_reader_to_editor(state);
        state.invalidate();
    }
}

fn handle_close(hwnd: HWND, state: &mut AppState) {
    state.sync_from_editor();
    for i in 0..state.tabs.len() {
        if state.tabs[i].dirty {
            if state.settings.zero_prompt_session
                && state.tabs[i].text.len() <= notezero::core::session::MAX_DRAFT_BYTES
            {
                continue;
            }
            state.parity.modal_open = true;
            let choice = prompt_save_changes(hwnd, &state.tabs[i].title);
            state.parity.modal_open = false;
            match choice {
                SaveChoice::Save => {
                    if !state.save_tab(i, false) {
                        return;
                    }
                }
                SaveChoice::Cancel => return,
                SaveChoice::DontSave => {
                    state.tabs[i].dirty = false;
                    if state.tabs[i].path.is_none() {
                        state.tabs[i].text.clear();
                    }
                }
            }
        }
    }
    save_session_journal(state);
    let mut wr = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        if GetWindowRect(hwnd, &mut wr) != 0 {
            state.settings.window_x = wr.left;
            state.settings.window_y = wr.top;
            state.settings.window_w = (wr.right - wr.left).max(state.metrics.min_window_w);
            state.settings.window_h = (wr.bottom - wr.top).max(state.metrics.min_window_h);
        }
    }
    save_settings(&state.settings);
    state.focus.destroy_bands();
    unsafe {
        DestroyWindow(hwnd);
    }
}

/// Appends the next 512 KiB chunk of a large file into the Win32 `EDIT` control while
/// preserving caret selection, first visible scroll line, and dirty flag.
pub(crate) fn hydrate_editor_step(state: &mut AppState) {
    if state.editor.is_null() {
        unsafe {
            KillTimer(state.hwnd, TIMER_HYDRATE_EDITOR);
        }
        return;
    }
    let start = state.tab().editor_hydrated_bytes;
    let total = state.tab().text.len();
    if start >= total {
        unsafe {
            KillTimer(state.hwnd, TIMER_HYDRATE_EDITOR);
        }
        return;
    }
    let end = next_chunk_end(&state.tab().text, start, HYDRATE_CHUNK_BYTES);
    let chunk_wide = fast_utf16_crlf_nul(&state.tab().text[start..end]);

    state.suppress_change = true;
    unsafe {
        let was_modified = SendMessageW(state.editor, EM_GETMODIFY, 0, 0);
        let mut sel_s: u32 = 0;
        let mut sel_e: u32 = 0;
        SendMessageW(
            state.editor,
            EM_GETSEL,
            (&mut sel_s as *mut u32) as WPARAM,
            (&mut sel_e as *mut u32) as LPARAM,
        );
        let first_vis = SendMessageW(state.editor, EM_GETFIRSTVISIBLELINE, 0, 0);

        SendMessageW(state.editor, WM_SETREDRAW, 0, 0);
        let cur_len = GetWindowTextLengthW(state.editor).max(0) as usize;
        SendMessageW(state.editor, EM_SETSEL, cur_len, cur_len as LPARAM);
        SendMessageW(
            state.editor,
            EM_REPLACESEL,
            0,
            chunk_wide.as_ptr() as LPARAM,
        );
        SendMessageW(state.editor, EM_SETSEL, sel_s as WPARAM, sel_e as LPARAM);
        let now_vis = SendMessageW(state.editor, EM_GETFIRSTVISIBLELINE, 0, 0);
        if now_vis != first_vis {
            SendMessageW(state.editor, EM_LINESCROLL, 0, first_vis - now_vis);
        }
        let keep_modified = if state.tab().dirty { was_modified } else { 0 };
        SendMessageW(state.editor, EM_SETMODIFY, keep_modified as WPARAM, 0);
        SendMessageW(state.editor, WM_SETREDRAW, 1, 0);
    }
    state.suppress_change = false;
    state.tab_mut().editor_hydrated_bytes = end;
    state.loader.notify_hydration(state.hwnd, end, total);
    if end >= total {
        unsafe {
            KillTimer(state.hwnd, TIMER_HYDRATE_EDITOR);
        }
    }
}

/// Synchronously hydrates the active tab's `EDIT` buffer at least through `target_byte`
/// so Find, Replace, and Outline jumps into the unhydrated tail select and scroll accurately.
pub(crate) fn ensure_editor_hydrated_to(state: &mut AppState, target_byte: usize) {
    if state.editor.is_null() {
        return;
    }
    let goal = target_byte.min(state.tab().text.len());
    while state.tab().editor_hydrated_bytes < goal {
        let before = state.tab().editor_hydrated_bytes;
        hydrate_editor_step(state);
        if state.tab().editor_hydrated_bytes <= before {
            break;
        }
    }
}

/// Synchronously finishes hydrating the active tab's `EDIT` buffer when an operation
/// (e.g., Select All or Go To Line) requires the full Win32 control content.
pub(crate) fn ensure_editor_hydrated(state: &mut AppState) {
    let total = state.tab().text.len();
    ensure_editor_hydrated_to(state, total);
}
