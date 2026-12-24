//! Native Fluent 2 Win32 Go To Line modal dialog (`Ctrl+G`).

use std::sync::atomic::AtomicBool;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH};
use windows_sys::Win32::UI::Controls::EM_SETSEL;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetWindowLongPtrW, SendMessageW, SetWindowLongPtrW,
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, ES_AUTOHSCROLL, GWLP_USERDATA, WM_CLOSE, WM_COMMAND,
    WM_DESTROY, WS_BORDER, WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::search::parse_goto_line;

use crate::win32::app::AppState;
use crate::win32::app_events::ensure_editor_hydrated;
use crate::win32::modal_util::{
    create_centered_modal, modal_color_msg, read_window_text, register_window_class,
    run_modal_loop, ModalLoopOpts, ModalSpec, ModalYPos,
};
use crate::win32::theme::{Palette, UiFonts};

const IDC_GOTO_INPUT: usize = 6301;
const IDC_GOTO_OK: usize = 6302;
const IDC_GOTO_CANCEL: usize = 6303;

static REGISTER_GOTO_CLASS: AtomicBool = AtomicBool::new(false);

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
    fn accept(&mut self) {
        let raw = read_window_text(self.input_hwnd);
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
    let cls = register_window_class(
        &REGISTER_GOTO_CLASS,
        hinst,
        "NoteZeroGoToLine",
        Some(goto_wnd_proc),
        true,
    );

    let client_w = scale_dp(320, dpi);
    let client_h = scale_dp(132, dpi);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE;
    let hwnd = create_centered_modal(&ModalSpec {
        hinst,
        owner,
        dpi,
        cls: &cls,
        title: "Go To Line",
        style,
        client_size: [client_w, client_h],
        y_pos: ModalYPos::UpperThird,
        dark: app.palette.dark,
    });
    if hwnd.is_null() {
        return;
    }

    let fonts = UiFonts::create(dpi);
    let pad = scale_dp(14, dpi);
    let label_h = scale_dp(20, dpi);
    let input_h = scale_dp(28, dpi);
    let btn_w = scale_dp(84, dpi);
    let btn_h = scale_dp(30, dpi);
    let gap = scale_dp(10, dpi);

    let label_txt = format!("Line number (1 – {total_ln}):");
    let init_val = cur_ln.to_string();
    let input_y = pad + label_h + scale_dp(6, dpi);
    let btn_y = input_y + input_h + gap + scale_dp(4, dpi);
    let cancel_x = client_w - pad - btn_w;
    let ok_x = cancel_x - gap - btn_w;
    let input_hwnd = unsafe {
        use crate::win32::fluent_draw::create_child_control;
        create_child_control(
            ("STATIC", &label_txt),
            WS_CHILD | WS_VISIBLE,
            [pad, pad, client_w - pad * 2, label_h],
            hwnd,
            0,
            hinst,
            fonts.ui,
        );
        let inp = create_child_control(
            ("EDIT", &init_val),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            [pad, input_y, client_w - pad * 2, input_h],
            hwnd,
            IDC_GOTO_INPUT,
            hinst,
            fonts.ui,
        );
        create_child_control(
            ("BUTTON", "Go To"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
            [ok_x, btn_y, btn_w, btn_h],
            hwnd,
            IDC_GOTO_OK,
            hinst,
            fonts.ui,
        );
        create_child_control(
            ("BUTTON", "Cancel"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
            [cancel_x, btn_y, btn_w, btn_h],
            hwnd,
            IDC_GOTO_CANCEL,
            hinst,
            fonts.ui,
        );
        inp
    };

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
    let dlg_ptr = &mut dlg as *mut GotoDlgState;
    unsafe fn on_goto_key(
        msg: &windows_sys::Win32::UI::WindowsAndMessaging::MSG,
        ptr: isize,
    ) -> bool {
        if msg.wParam as u16 == VK_RETURN {
            (*(ptr as *mut GotoDlgState)).accept();
            return true;
        }
        false
    }
    unsafe {
        run_modal_loop(
            &ModalLoopOpts {
                hwnd,
                owner,
                state_ptr: dlg_ptr as isize,
                closed_ptr: std::ptr::addr_of!((*dlg_ptr).closed),
                focus_hwnd: input_hwnd,
                select_all: true,
                use_dialog_msg: false,
                esc_closes: true,
            },
            Some(on_goto_key),
        );
        DeleteObject(bg_brush);
        DeleteObject(surface_brush);
    }
    app.parity.modal_open = false;

    if let Some(target) = dlg.chosen_line {
        app.jump_to_source_line(target);
        app.notify_owned(format!("Jumped to line {target} of {total_ln}"), false);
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

    if let Some(res) = unsafe {
        modal_color_msg(
            hwnd,
            msg,
            wparam,
            &st.palette,
            st.bg_brush,
            st.surface_brush,
            true,
        )
    } {
        return res;
    }
    match msg {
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
