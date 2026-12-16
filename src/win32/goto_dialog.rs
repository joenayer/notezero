//! Native Fluent 2 Win32 Go To Line modal dialog (`Ctrl+G`).

use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, SetBkColor, SetTextColor,
    UpdateWindow, HBRUSH, HDC, PAINTSTRUCT,
};
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SetFocus, VK_ESCAPE, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, LoadCursorW,
    PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
    ShowWindow, TranslateMessage, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW,
    ES_AUTOHSCROLL, GWLP_USERDATA, HMENU, IDC_ARROW, MSG, SW_SHOW, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_PAINT,
    WM_SETFONT, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::search::parse_goto_line;

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::app_events::ensure_editor_hydrated;
use crate::win32::theme::{apply_dark_titlebar, Palette, UiFonts};
use crate::win32::{from_wide, to_wide};

const IDC_GOTO_INPUT: usize = 6301;
const IDC_GOTO_OK: usize = 6302;
const IDC_GOTO_CANCEL: usize = 6303;

static REGISTER_GOTO_CLASS: Once = Once::new();

struct GotoDlgState {
    hwnd: HWND,
    input_hwnd: HWND,
    palette: Palette,
    bg_brush: HBRUSH,
    surface_brush: HBRUSH,
    total_lines: usize,
    chosen_line: Option<usize>,
    closed: bool,
}

impl GotoDlgState {
    fn read_input(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.input_hwnd).max(0) as usize;
            let mut buf = vec![0u16; len + 1];
            if len > 0 {
                GetWindowTextW(self.input_hwnd, buf.as_mut_ptr(), buf.len() as i32);
            }
            from_wide(&buf)
        }
    }

    fn accept(&mut self) {
        let raw = self.read_input();
        if let Some(line) = parse_goto_line(&raw, self.total_lines) {
            self.chosen_line = Some(line);
            unsafe {
                DestroyWindow(self.hwnd);
            }
        } else {
            unsafe {
                SetFocus(self.input_hwnd);
                SendMessageW(self.input_hwnd, EM_SETSEL, 0, -1);
            }
        }
    }
}

/// Opens the native Fluent 2 Go To Line modal dialog (`Ctrl+G`) and jumps to the chosen line.
pub(crate) fn show_goto_line_dialog(app: &mut AppState) {
    ensure_editor_hydrated(app);
    let _ = app.poll_editor_caret();
    let cur_ln = app.tab().cursor_line.max(1);
    let total_ln = app.tab().stats.lines.max(1);

    let hinst = app.hinst;
    let owner = app.hwnd;
    let dpi = app.window_dpi();
    let cls = to_wide("NoteZeroGoToLine");

    REGISTER_GOTO_CLASS.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(goto_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        unsafe {
            RegisterClassExW(&wc);
        }
    });

    let client_w = scale_dp(320, dpi);
    let client_h = scale_dp(132, dpi);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE;
    let mut adj = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        AdjustWindowRectExForDpi(&mut adj, style, 0, 0, dpi);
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
        let _ = GetWindowRect(owner, &mut owner_r);
    }
    let pos_x = (owner_r.left + ((owner_r.right - owner_r.left) - win_w) / 2).max(20);
    let pos_y = (owner_r.top + ((owner_r.bottom - owner_r.top) - win_h) / 3).max(20);

    let title = to_wide("Go To Line");
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            pos_x,
            pos_y,
            win_w,
            win_h,
            owner,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return;
    }

    apply_dark_titlebar(hwnd, app.palette.dark);
    let fonts = UiFonts::create(dpi);
    let pad = scale_dp(14, dpi);
    let label_h = scale_dp(20, dpi);
    let input_h = scale_dp(28, dpi);
    let btn_w = scale_dp(84, dpi);
    let btn_h = scale_dp(30, dpi);
    let gap = scale_dp(10, dpi);

    let static_cls = to_wide("STATIC");
    let label_txt = to_wide(&format!("Line number (1 – {total_ln}):"));
    let label_hwnd = unsafe {
        CreateWindowExW(
            0,
            static_cls.as_ptr(),
            label_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            pad,
            pad,
            client_w - pad * 2,
            label_h,
            hwnd,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };

    let edit_cls = to_wide("EDIT");
    let init_val = to_wide(&cur_ln.to_string());
    let input_y = pad + label_h + scale_dp(6, dpi);
    let input_hwnd = unsafe {
        CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            init_val.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            pad,
            input_y,
            client_w - pad * 2,
            input_h,
            hwnd,
            IDC_GOTO_INPUT as HMENU,
            hinst,
            std::ptr::null(),
        )
    };

    let btn_cls = to_wide("BUTTON");
    let ok_txt = to_wide("Go To");
    let cancel_txt = to_wide("Cancel");
    let btn_y = input_y + input_h + gap + scale_dp(4, dpi);
    let cancel_x = client_w - pad - btn_w;
    let ok_x = cancel_x - gap - btn_w;

    let ok_hwnd = unsafe {
        CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            ok_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            ok_x,
            btn_y,
            btn_w,
            btn_h,
            hwnd,
            IDC_GOTO_OK as HMENU,
            hinst,
            std::ptr::null(),
        )
    };
    let cancel_hwnd = unsafe {
        CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            cancel_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            cancel_x,
            btn_y,
            btn_w,
            btn_h,
            hwnd,
            IDC_GOTO_CANCEL as HMENU,
            hinst,
            std::ptr::null(),
        )
    };

    unsafe {
        SendMessageW(label_hwnd, WM_SETFONT, fonts.ui as WPARAM, 1);
        SendMessageW(input_hwnd, WM_SETFONT, fonts.ui as WPARAM, 1);
        SendMessageW(ok_hwnd, WM_SETFONT, fonts.ui as WPARAM, 1);
        SendMessageW(cancel_hwnd, WM_SETFONT, fonts.ui as WPARAM, 1);
    }

    let bg_brush = unsafe { CreateSolidBrush(app.palette.window_bg) };
    let surface_brush = unsafe { CreateSolidBrush(app.palette.surface_bg) };
    let mut dlg = GotoDlgState {
        hwnd,
        input_hwnd,
        palette: app.palette,
        bg_brush,
        surface_brush,
        total_lines: total_ln,
        chosen_line: None,
        closed: false,
    };

    app.parity.modal_open = true;
    let state_ptr = (&mut dlg as *mut GotoDlgState) as isize;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
        EnableWindow(owner, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetFocus(input_hwnd);
        SendMessageW(input_hwnd, EM_SETSEL, 0, -1);

        let mut msg: MSG = std::mem::zeroed();
        loop {
            if dlg.closed {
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
                let vk = msg.wParam as u16;
                if vk == VK_ESCAPE {
                    DestroyWindow(hwnd);
                    continue;
                }
                if vk == VK_RETURN {
                    dlg.accept();
                    continue;
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
        DeleteObject(bg_brush);
        DeleteObject(surface_brush);
    }
    app.parity.modal_open = false;

    if let Some(target) = dlg.chosen_line {
        app.jump_to_source_line(target);
        app.status_notice = Some(StatusNotice::info(format!(
            "Jumped to line {target} of {total_ln}"
        )));
        app.invalidate();
    }
}

unsafe extern "system" fn goto_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut GotoDlgState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let st = unsafe { &mut *ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut cr = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            unsafe {
                GetClientRect(hwnd, &mut cr);
                FillRect(hdc, &cr, st.surface_brush);
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            unsafe {
                SetTextColor(hdc, st.palette.text_primary);
                SetBkColor(hdc, st.palette.window_bg);
            }
            st.bg_brush as LRESULT
        }
        WM_CTLCOLORSTATIC => {
            let hdc = wparam as HDC;
            unsafe {
                SetTextColor(hdc, st.palette.text_primary);
                SetBkColor(hdc, st.palette.surface_bg);
            }
            st.surface_brush as LRESULT
        }
        WM_COMMAND => {
            let cmd_id = wparam & 0xFFFF;
            if cmd_id == IDC_GOTO_OK {
                st.accept();
            } else if cmd_id == IDC_GOTO_CANCEL {
                unsafe {
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_CLOSE => {
            unsafe {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            st.closed = true;
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
