//! Shared Win32 dialog/window helpers to eliminate duplicated modal boilerplate
//! across Settings, Go To Line, Command Palette, Find in Files, and Focus bands.

use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, FillRect, SetBkColor, SetTextColor, UpdateWindow, HBRUSH, HDC,
    PAINTSTRUCT,
};
use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_REPLACESEL, EM_SCROLLCARET, EM_SETSEL};
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, IsDialogMessageW, LoadCursorW, MessageBoxW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW, MSG, SW_SHOW,
    WM_CTLCOLORBTN, WM_CTLCOLOREDIT, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_ERASEBKGND,
    WM_KEYDOWN, WM_PAINT, WNDCLASSEXW, WNDPROC,
};

use crate::win32::theme::{apply_dark_titlebar, Palette};
use crate::win32::{from_wide, to_wide};

#[derive(Clone, Copy)]
pub(crate) enum ModalYPos {
    Center,
    UpperThird,
    TopOffset(i32),
}

pub(crate) struct ModalSpec<'a> {
    pub(crate) hinst: HINSTANCE,
    pub(crate) owner: HWND,
    pub(crate) dpi: u32,
    pub(crate) cls: &'a [u16],
    pub(crate) title: &'a str,
    pub(crate) style: u32,
    pub(crate) client_size: [i32; 2],
    pub(crate) y_pos: ModalYPos,
    pub(crate) dark: bool,
}

/// Registers a standard `CS_HREDRAW | CS_VREDRAW` Win32 window class once and returns its wide name.
#[inline(never)]
pub(crate) fn register_window_class(
    registered: &AtomicBool,
    hinst: HINSTANCE,
    class_name: &str,
    wnd_proc: WNDPROC,
    with_arrow_cursor: bool,
) -> Vec<u16> {
    let cls = to_wide(class_name);
    if !registered.swap(true, Ordering::AcqRel) {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: wnd_proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: if with_arrow_cursor {
                unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) }
            } else {
                std::ptr::null_mut()
            },
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        unsafe {
            RegisterClassExW(&wc);
        }
    }
    cls
}

/// Spawns a single monomorphization of `std::thread::spawn` for all Win32 background workers.
#[inline(never)]
pub(crate) fn spawn_bg(work: Box<dyn FnOnce() + Send>) {
    let _ = std::thread::spawn(work);
}

/// Creates a DPI-adjusted modal window positioned relative to `owner` and applies dark titlebar.
#[inline(never)]
pub(crate) fn create_centered_modal(spec: &ModalSpec<'_>) -> HWND {
    let mut adj = RECT {
        left: 0,
        top: 0,
        right: spec.client_size[0],
        bottom: spec.client_size[1],
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut adj, spec.style, 0, 0, spec.dpi);
    }
    let win_w = adj.right - adj.left;
    let win_h = adj.bottom - adj.top;

    let mut owner_r = RECT {
        left: 120,
        top: 80,
        right: 920,
        bottom: 680,
    };
    unsafe {
        let _ = GetWindowRect(spec.owner, &mut owner_r);
    }
    let pos_x = (owner_r.left + ((owner_r.right - owner_r.left) - win_w) / 2).max(20);
    let pos_y = match spec.y_pos {
        ModalYPos::Center => (owner_r.top + ((owner_r.bottom - owner_r.top) - win_h) / 2).max(20),
        ModalYPos::UpperThird => {
            (owner_r.top + ((owner_r.bottom - owner_r.top) - win_h) / 3).max(20)
        }
        ModalYPos::TopOffset(dy) => (owner_r.top + dy).max(20),
    };

    let wide_title = to_wide(spec.title);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            spec.cls.as_ptr(),
            wide_title.as_ptr(),
            spec.style,
            pos_x,
            pos_y,
            win_w,
            win_h,
            spec.owner,
            std::ptr::null_mut(),
            spec.hinst,
            std::ptr::null(),
        )
    };
    if !hwnd.is_null() {
        apply_dark_titlebar(hwnd, spec.dark);
    }
    hwnd
}

/// Reads the full UTF-16 text of a Win32 control into a Rust `String`.
#[inline(never)]
pub(crate) fn read_window_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        from_wide(&buf)
    }
}

/// Shows a native Win32 `MessageBoxW` with UTF-8 title/body converted once.
#[inline(never)]
pub(crate) fn show_message_box(hwnd: HWND, title: &str, message: &str, flags: u32) -> i32 {
    let t = to_wide(title);
    let m = to_wide(message);
    unsafe { MessageBoxW(hwnd, m.as_ptr(), t.as_ptr(), flags) }
}

pub(crate) struct ModalLoopOpts {
    pub(crate) hwnd: HWND,
    pub(crate) owner: HWND,
    pub(crate) state_ptr: isize,
    pub(crate) closed_ptr: *const bool,
    pub(crate) focus_hwnd: HWND,
    pub(crate) select_all: bool,
    pub(crate) use_dialog_msg: bool,
    pub(crate) esc_closes: bool,
}

/// Runs a standard owner-disabled Win32 modal dialog message loop and restores owner focus on exit.
#[inline(never)]
pub(crate) unsafe fn run_modal_loop(
    opts: &ModalLoopOpts,
    on_keydown: Option<unsafe fn(&MSG, isize) -> bool>,
) {
    SetWindowLongPtrW(opts.hwnd, GWLP_USERDATA, opts.state_ptr);
    EnableWindow(opts.owner, 0);
    ShowWindow(opts.hwnd, SW_SHOW);
    UpdateWindow(opts.hwnd);
    if !opts.focus_hwnd.is_null() {
        SetFocus(opts.focus_hwnd);
        if opts.select_all {
            SendMessageW(opts.focus_hwnd, EM_SETSEL, 0, -1);
        }
    }

    let mut msg: MSG = std::mem::zeroed();
    loop {
        if *opts.closed_ptr {
            break;
        }
        let ret = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
        if ret == 0 {
            PostQuitMessage(msg.wParam as i32);
            break;
        }
        if ret < 0 {
            break;
        }
        if msg.message == WM_KEYDOWN {
            if opts.esc_closes && msg.wParam as u16 == VK_ESCAPE {
                DestroyWindow(opts.hwnd);
                continue;
            }
            if let Some(cb) = on_keydown {
                if cb(&msg, opts.state_ptr) {
                    continue;
                }
            }
        }
        if !opts.use_dialog_msg || IsDialogMessageW(opts.hwnd, &msg) == 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    if !*opts.closed_ptr {
        DestroyWindow(opts.hwnd);
        SetWindowLongPtrW(opts.hwnd, GWLP_USERDATA, 0);
    }

    EnableWindow(opts.owner, 1);
    SetForegroundWindow(opts.owner);
}

/// Reads the current UTF-16 selection `(start, end)` from a Win32 `EDIT`/`RICHEDIT` control.
#[inline(never)]
pub(crate) fn editor_get_sel_u32(editor: HWND) -> (u32, u32) {
    let (mut s, mut e): (u32, u32) = (0, 0);
    unsafe {
        SendMessageW(
            editor,
            EM_GETSEL,
            (&mut s as *mut u32) as WPARAM,
            (&mut e as *mut u32) as LPARAM,
        );
    }
    (s, e)
}

/// Sets the selection in a Win32 `EDIT`/`RICHEDIT` control and scrolls the caret into view.
#[inline(never)]
pub(crate) fn editor_set_sel_scroll(editor: HWND, start: usize, end: isize) {
    unsafe {
        SendMessageW(editor, EM_SETSEL, start as WPARAM, end as LPARAM);
        SendMessageW(editor, EM_SCROLLCARET, 0, 0);
    }
}

/// Replaces the current selection in a Win32 `EDIT`/`RICHEDIT` control with UTF-8 `text`.
#[inline(never)]
pub(crate) fn editor_replace_sel_utf8(editor: HWND, text: &str) {
    let w = to_wide(text);
    unsafe {
        SendMessageW(editor, EM_REPLACESEL, 1, w.as_ptr() as LPARAM);
    }
}

/// Shared `WM_ERASEBKGND`/`WM_PAINT`/`WM_CTLCOLOR*` handler for Fluent 2 modal dialogs.
#[inline(never)]
pub(crate) unsafe fn modal_color_msg(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    palette: &Palette,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
    paint_surface: bool,
) -> Option<LRESULT> {
    let (pane_col, pane_br, ctrl_col, ctrl_br) = if paint_surface {
        (
            palette.surface_bg,
            surface_brush,
            palette.window_bg,
            bg_brush,
        )
    } else {
        (
            palette.window_bg,
            bg_brush,
            palette.surface_bg,
            surface_brush,
        )
    };
    match msg {
        WM_ERASEBKGND => Some(1),
        WM_PAINT => Some(paint_solid_bg(hwnd, pane_br)),
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            Some(ctl_color(wparam, palette.text_primary, pane_col, pane_br))
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            Some(ctl_color(wparam, palette.text_primary, ctrl_col, ctrl_br))
        }
        _ => None,
    }
}

unsafe fn paint_solid_bg(hwnd: HWND, brush: HBRUSH) -> LRESULT {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut cr);
    FillRect(hdc, &cr, brush);
    EndPaint(hwnd, &ps);
    0
}

#[inline(never)]
pub(crate) unsafe fn ctl_color(wparam: WPARAM, fg: u32, bg: u32, brush: HBRUSH) -> LRESULT {
    let hdc = wparam as HDC;
    SetTextColor(hdc, fg);
    SetBkColor(hdc, bg);
    brush as LRESULT
}
