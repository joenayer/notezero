//! Native Windows 11 Fluent 2 Settings dialog with live-apply theme, accent, view mode,
//! word wrap, document outline, and editor font size controls persisted to `notezero.ini`.

use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, EndPaint, FillRect, InvalidateRect, SelectObject, SetBkMode,
    SetTextColor, UpdateWindow, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, HDC, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetClientRect, GetMessageW, GetWindowLongPtrW, GetWindowRect, LoadCursorW, RegisterClassExW,
    SetCursor, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HTCLIENT, IDC_ARROW, IDC_HAND, MSG, SW_SHOW, WM_CLOSE, WM_DESTROY,
    WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR,
    WNDCLASSEXW, WS_CAPTION, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

use notezero::core::design_tokens::scale_dp;
use notezero::core::settings::{AccentMode, ReaderMode, ThemeMode};

use crate::win32::app::AppState;
use crate::win32::dialogs::{choose_font_dialog, save_settings};
use crate::win32::fluent_draw::{
    fill_and_stroke_round_rect, fill_circle, fill_round_rect, stroke_round_rect,
};
use crate::win32::theme::apply_dark_titlebar;
use crate::win32::to_wide;

const MIN_FONT_PT: i32 = 9;
const MAX_FONT_PT: i32 = 24;

static REGISTER_CLASS: Once = Once::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SettingsHit {
    #[default]
    None,
    Theme(ThemeMode),
    Accent(AccentMode),
    ViewMode(ReaderMode),
    WordWrap,
    Outline,
    FontDec,
    FontInc,
    ChooseFont,
    Close,
}

struct HitItem {
    rect: RECT,
    hit: SettingsHit,
}

struct SettingsDlgState<'a> {
    app: &'a mut AppState,
    hwnd: HWND,
    dpi: u32,
    hover: SettingsHit,
    pressed: SettingsHit,
    hover_tracking: bool,
    hits: Vec<HitItem>,
    closed: bool,
}

impl SettingsDlgState<'_> {
    fn hit_test(&self, x: i32, y: i32) -> SettingsHit {
        for item in &self.hits {
            if x >= item.rect.left
                && x < item.rect.right
                && y >= item.rect.top
                && y < item.rect.bottom
            {
                return item.hit;
            }
        }
        SettingsHit::None
    }

    fn apply_hit(&mut self, hit: SettingsHit) {
        match hit {
            SettingsHit::Theme(mode) => {
                self.app.apply_theme(mode);
                save_settings(&self.app.settings);
                apply_dark_titlebar(self.hwnd, self.app.palette.dark);
            }
            SettingsHit::Accent(mode) => {
                self.app.apply_accent_mode(mode);
                save_settings(&self.app.settings);
            }
            SettingsHit::ViewMode(mode) => {
                self.app.set_reader_mode(mode);
                save_settings(&self.app.settings);
            }
            SettingsHit::WordWrap => {
                self.app.toggle_word_wrap();
                save_settings(&self.app.settings);
            }
            SettingsHit::Outline => {
                self.app.toggle_outline();
                save_settings(&self.app.settings);
            }
            SettingsHit::FontDec => {
                let next = (self.app.settings.font_size - 1).clamp(MIN_FONT_PT, MAX_FONT_PT);
                if next != self.app.settings.font_size {
                    self.app.settings.font_size = next;
                    self.app.rebuild_fonts_and_brushes();
                    self.app.invalidate();
                    save_settings(&self.app.settings);
                }
            }
            SettingsHit::FontInc => {
                let next = (self.app.settings.font_size + 1).clamp(MIN_FONT_PT, MAX_FONT_PT);
                if next != self.app.settings.font_size {
                    self.app.settings.font_size = next;
                    self.app.rebuild_fonts_and_brushes();
                    self.app.invalidate();
                    save_settings(&self.app.settings);
                }
            }
            SettingsHit::ChooseFont => {
                if let Some((name, pt)) = choose_font_dialog(
                    self.hwnd,
                    &self.app.settings.font_name,
                    self.app.settings.font_size,
                    self.dpi,
                ) {
                    self.app.settings.font_name = name;
                    self.app.settings.font_size = pt.clamp(8, 72);
                    self.app.rebuild_fonts_and_brushes();
                    self.app.invalidate();
                    save_settings(&self.app.settings);
                }
            }
            SettingsHit::Close => {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
                return;
            }
            SettingsHit::None => return,
        }
        unsafe {
            UpdateWindow(self.app.hwnd);
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }
}

/// Opens the native Fluent 2 Settings modal window owned by the main window.
pub(crate) fn show_settings_dialog(app: &mut AppState) {
    let hinst = app.hinst;
    let owner = app.hwnd;
    let dpi = app.window_dpi();
    let cls = to_wide("NoteZeroSettingsWindow");

    REGISTER_CLASS.call_once(|| {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(settings_wnd_proc),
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

    let client_w = scale_dp(516, dpi);
    let client_h = scale_dp(464, dpi);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE;
    let mut adj = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        AdjustWindowRectEx(&mut adj, style, 0, 0);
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
    let pos_y = (owner_r.top + ((owner_r.bottom - owner_r.top) - win_h) / 2).max(20);

    let title = to_wide("NoteZero Settings");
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

    let mut dlg_state = SettingsDlgState {
        app,
        hwnd,
        dpi,
        hover: SettingsHit::None,
        pressed: SettingsHit::None,
        hover_tracking: false,
        hits: Vec::with_capacity(16),
        closed: false,
    };
    let state_ptr = (&mut dlg_state as *mut SettingsDlgState<'_>) as isize;

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr);
        EnableWindow(owner, 0);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut msg: MSG = std::mem::zeroed();
        while !dlg_state.closed && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        EnableWindow(owner, 1);
        SetForegroundWindow(owner);
    }
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SettingsDlgState<'_>;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let st = unsafe { &mut *ptr };

    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_settings_dialog(st);
            0
        }
        WM_MOUSEMOVE => {
            if !st.hover_tracking {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    TrackMouseEvent(&mut tme);
                }
                st.hover_tracking = true;
            }
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let next = st.hit_test(x, y);
            if next != st.hover {
                st.hover = next;
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            st.hover_tracking = false;
            if st.hover != SettingsHit::None || st.pressed != SettingsHit::None {
                st.hover = SettingsHit::None;
                st.pressed = SettingsHit::None;
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_SETCURSOR => {
            if (lparam & 0xFFFF) as u32 == HTCLIENT && st.hover != SettingsHit::None {
                unsafe {
                    let hand = LoadCursorW(std::ptr::null_mut(), IDC_HAND);
                    SetCursor(hand);
                }
                return 1;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let hit = st.hit_test(x, y);
            if hit != SettingsHit::None {
                st.pressed = hit;
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            let prev = st.pressed;
            st.pressed = SettingsHit::None;
            if prev != SettingsHit::None && st.hit_test(x, y) == prev {
                st.apply_hit(prev);
            } else {
                unsafe {
                    InvalidateRect(hwnd, std::ptr::null(), 0);
                }
            }
            0
        }
        WM_KEYDOWN => {
            if wparam as u16 == VK_ESCAPE {
                unsafe {
                    DestroyWindow(hwnd);
                }
                return 0;
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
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

fn paint_settings_dialog(st: &mut SettingsDlgState<'_>) {
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let hdc = unsafe { BeginPaint(st.hwnd, &mut ps) };
    let mut cr = RECT {
        left: 0,
        top: 0,
        right: 476,
        bottom: 464,
    };
    unsafe {
        GetClientRect(st.hwnd, &mut cr);
    }
    let w = (cr.right - cr.left).max(1);
    let h = (cr.bottom - cr.top).max(1);
    let dpi = st.dpi;
    let p = st.app.palette;
    let f = &st.app.ui_fonts;
    let settings = &st.app.settings;

    st.hits.clear();

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);
        let bg = CreateSolidBrush(p.surface_bg);
        FillRect(mem_dc, &cr, bg);
        DeleteObject(bg);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let pad = scale_dp(18, dpi);
        let card_pad = scale_dp(14, dpi);
        let card_rad = scale_dp(8, dpi);
        let ctrl_rad = scale_dp(4, dpi);
        let row_h = scale_dp(34, dpi);
        let card_gap = scale_dp(12, dpi);
        let inner_w = w - pad * 2;
        let old_font = SelectObject(mem_dc, f.ui_semibold);

        // Header
        let mut y = scale_dp(14, dpi);
        draw_label(
            mem_dc,
            rc(pad, y, w - pad, y + scale_dp(22, dpi)),
            "Settings",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        y += scale_dp(22, dpi);
        draw_label(
            mem_dc,
            rc(pad, y, w - pad, y + scale_dp(18, dpi)),
            "Changes apply immediately and are saved to notezero.ini",
            f.small,
            p.text_muted,
            DT_LEFT,
        );
        y += scale_dp(24, dpi);

        // Card 1: Theme & Accent
        let card1_h = card_pad * 2 + row_h * 2 + scale_dp(10, dpi);
        let card1 = rc(pad, y, pad + inner_w, y + card1_h);
        fill_and_stroke_round_rect(mem_dc, card1, p.callout_bg, p.border, card_rad);

        let r1_top = y + card_pad;
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r1_top,
                pad + scale_dp(120, dpi),
                r1_top + row_h,
            ),
            "Theme",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        let theme_seg = rc(
            pad + scale_dp(122, dpi),
            r1_top + scale_dp(2, dpi),
            pad + inner_w - card_pad,
            r1_top + row_h - scale_dp(2, dpi),
        );
        let theme_opts = [
            ("System", SettingsHit::Theme(ThemeMode::System)),
            ("Light Mica", SettingsHit::Theme(ThemeMode::Light)),
            ("Dark Mica", SettingsHit::Theme(ThemeMode::Dark)),
            ("Warm Paper", SettingsHit::Theme(ThemeMode::Paper)),
        ];
        let mut dctx = DrawCtx {
            hdc: mem_dc,
            palette: &p,
            fonts: f,
            hover: st.hover,
            pressed: st.pressed,
            dpi,
            hits: &mut st.hits,
        };
        dctx.segmented(theme_seg, &theme_opts, SettingsHit::Theme(settings.theme));

        let r2_top = r1_top + row_h + scale_dp(10, dpi);
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r2_top,
                pad + scale_dp(120, dpi),
                r2_top + row_h,
            ),
            "Accent",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        let accent_seg = rc(
            pad + scale_dp(122, dpi),
            r2_top + scale_dp(2, dpi),
            pad + inner_w - card_pad,
            r2_top + row_h - scale_dp(2, dpi),
        );
        let accent_opts = [
            ("Windows Accent", SettingsHit::Accent(AccentMode::System)),
            ("NoteZero Blue", SettingsHit::Accent(AccentMode::Preset)),
        ];
        dctx.segmented(
            accent_seg,
            &accent_opts,
            SettingsHit::Accent(settings.accent_mode),
        );

        y = card1.bottom + card_gap;

        // Card 2: Default View Mode, Word Wrap, Document Outline
        let card2_h = card_pad * 2 + row_h * 3 + scale_dp(16, dpi);
        let card2 = rc(pad, y, pad + inner_w, y + card2_h);
        fill_and_stroke_round_rect(mem_dc, card2, p.callout_bg, p.border, card_rad);

        let r3_top = y + card_pad;
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r3_top,
                pad + scale_dp(146, dpi),
                r3_top + row_h,
            ),
            "Default View Mode",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        let view_seg = rc(
            pad + scale_dp(152, dpi),
            r3_top + scale_dp(2, dpi),
            pad + inner_w - card_pad,
            r3_top + row_h - scale_dp(2, dpi),
        );
        let view_opts = [
            ("Reader", SettingsHit::ViewMode(ReaderMode::Reader)),
            ("Split", SettingsHit::ViewMode(ReaderMode::Split)),
            ("Source", SettingsHit::ViewMode(ReaderMode::Source)),
        ];
        dctx.segmented(
            view_seg,
            &view_opts,
            SettingsHit::ViewMode(settings.reader_mode),
        );

        let r4_top = r3_top + row_h + scale_dp(8, dpi);
        dctx.toggle_row(
            rc(
                pad + card_pad,
                r4_top,
                pad + inner_w - card_pad,
                r4_top + row_h,
            ),
            "Word Wrap",
            if settings.word_wrap { "On" } else { "Off" },
            settings.word_wrap,
            SettingsHit::WordWrap,
        );

        let r5_top = r4_top + row_h + scale_dp(8, dpi);
        dctx.toggle_row(
            rc(
                pad + card_pad,
                r5_top,
                pad + inner_w - card_pad,
                r5_top + row_h,
            ),
            "Document Outline",
            if settings.show_outline {
                "Show"
            } else {
                "Hide"
            },
            settings.show_outline,
            SettingsHit::Outline,
        );

        y = card2.bottom + card_gap;

        // Card 3: Editor Font Size & Choose Font
        let card3_h = card_pad * 2 + row_h + scale_dp(18, dpi);
        let card3 = rc(pad, y, pad + inner_w, y + card3_h);
        fill_and_stroke_round_rect(mem_dc, card3, p.callout_bg, p.border, card_rad);

        let r6_top = y + card_pad;
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r6_top,
                pad + scale_dp(190, dpi),
                r6_top + scale_dp(20, dpi),
            ),
            "Editor Font Size",
            f.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        draw_label(
            mem_dc,
            rc(
                pad + card_pad,
                r6_top + scale_dp(20, dpi),
                pad + scale_dp(210, dpi),
                r6_top + scale_dp(40, dpi),
            ),
            &settings.font_name,
            f.small,
            p.text_muted,
            DT_LEFT,
        );

        let ctrl_top = r6_top + scale_dp(6, dpi);
        let ctrl_bot = ctrl_top + scale_dp(30, dpi);
        let choose_w = scale_dp(106, dpi);
        let choose_r = rc(
            card3.right - card_pad - choose_w,
            ctrl_top,
            card3.right - card_pad,
            ctrl_bot,
        );
        dctx.button(
            choose_r,
            "Choose Font...",
            false,
            SettingsHit::ChooseFont,
            ctrl_rad,
        );

        let step_w = scale_dp(30, dpi);
        let val_w = scale_dp(48, dpi);
        let gap = scale_dp(6, dpi);
        let inc_r = rc(
            choose_r.left - gap - step_w,
            ctrl_top,
            choose_r.left - gap,
            ctrl_bot,
        );
        let val_r = rc(inc_r.left - val_w, ctrl_top, inc_r.left, ctrl_bot);
        let dec_r = rc(val_r.left - step_w, ctrl_top, val_r.left, ctrl_bot);
        dctx.button(dec_r, "−", false, SettingsHit::FontDec, ctrl_rad);
        let pt_lbl = format!("{} pt", settings.font_size);
        draw_label(
            mem_dc,
            val_r,
            &pt_lbl,
            f.ui_semibold,
            p.text_primary,
            DT_CENTER,
        );
        dctx.button(inc_r, "+", false, SettingsHit::FontInc, ctrl_rad);

        // Footer Done button
        let done_w = scale_dp(92, dpi);
        let done_h = scale_dp(32, dpi);
        let done_r = rc(
            w - pad - done_w,
            (h - pad - done_h).max(card3.bottom + scale_dp(12, dpi)),
            w - pad,
            (h - pad).max(card3.bottom + scale_dp(12, dpi) + done_h),
        );
        dctx.button(done_r, "Done", true, SettingsHit::Close, ctrl_rad);

        SelectObject(mem_dc, old_font);
        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
    unsafe {
        EndPaint(st.hwnd, &ps);
    }
}

struct DrawCtx<'a> {
    hdc: HDC,
    palette: &'a crate::win32::theme::Palette,
    fonts: &'a crate::win32::theme::UiFonts,
    hover: SettingsHit,
    pressed: SettingsHit,
    dpi: u32,
    hits: &'a mut Vec<HitItem>,
}

impl DrawCtx<'_> {
    fn segmented(&mut self, track: RECT, options: &[(&str, SettingsHit)], selected: SettingsHit) {
        let p = self.palette;
        let rad = scale_dp(5, self.dpi);
        fill_and_stroke_round_rect(self.hdc, track, p.surface_subtle, p.border, rad);

        let count = options.len().max(1) as i32;
        let total_w = (track.right - track.left).max(1);
        let seg_w = total_w / count;
        let inset = scale_dp(2, self.dpi).max(1);
        let thumb_rad = scale_dp(4, self.dpi);

        for (idx, &(label, hit)) in options.iter().enumerate() {
            let left = track.left + (idx as i32) * seg_w;
            let right = if idx + 1 == options.len() {
                track.right
            } else {
                left + seg_w
            };
            let cell = RECT {
                left,
                top: track.top,
                right,
                bottom: track.bottom,
            };
            self.hits.push(HitItem { rect: cell, hit });

            let thumb = RECT {
                left: left + inset,
                top: track.top + inset,
                right: right - inset,
                bottom: track.bottom - inset,
            };
            let is_sel = hit == selected;
            if is_sel {
                fill_and_stroke_round_rect(
                    self.hdc,
                    thumb,
                    p.tab_active_bg,
                    p.control_stroke,
                    thumb_rad,
                );
            } else if self.pressed == hit {
                fill_round_rect(self.hdc, thumb, p.pressed_bg, thumb_rad);
            } else if self.hover == hit {
                fill_round_rect(self.hdc, thumb, p.hover_bg, thumb_rad);
            }
            let font = if is_sel {
                self.fonts.small_semibold
            } else {
                self.fonts.small
            };
            let fg = if is_sel {
                p.accent
            } else if self.hover == hit {
                p.text_primary
            } else {
                p.text_muted
            };
            draw_label(self.hdc, thumb, label, font, fg, DT_CENTER);
        }
    }

    fn toggle_row(&mut self, row: RECT, label: &str, state_txt: &str, on: bool, hit: SettingsHit) {
        let p = self.palette;
        let switch_w = scale_dp(40, self.dpi);
        let switch_h = scale_dp(20, self.dpi);
        let switch_top = row.top + ((row.bottom - row.top) - switch_h) / 2;
        let switch_r = RECT {
            left: row.right - switch_w,
            top: switch_top,
            right: row.right,
            bottom: switch_top + switch_h,
        };
        let hit_r = RECT {
            left: row.right - switch_w - scale_dp(48, self.dpi),
            top: row.top,
            right: row.right,
            bottom: row.bottom,
        };
        self.hits.push(HitItem { rect: hit_r, hit });

        draw_label(
            self.hdc,
            RECT {
                left: row.left,
                top: row.top,
                right: hit_r.left - scale_dp(8, self.dpi),
                bottom: row.bottom,
            },
            label,
            self.fonts.ui_semibold,
            p.text_primary,
            DT_LEFT,
        );
        draw_label(
            self.hdc,
            RECT {
                left: hit_r.left,
                top: row.top,
                right: switch_r.left - scale_dp(8, self.dpi),
                bottom: row.bottom,
            },
            state_txt,
            self.fonts.small,
            if on { p.accent } else { p.text_muted },
            DT_RIGHT,
        );

        let pill_rad = (switch_h / 2).max(4);
        if on {
            fill_round_rect(self.hdc, switch_r, p.accent, pill_rad);
        } else {
            let bg = if self.pressed == hit {
                p.pressed_bg
            } else if self.hover == hit {
                p.hover_bg
            } else {
                p.surface_subtle
            };
            fill_round_rect(self.hdc, switch_r, bg, pill_rad);
            stroke_round_rect(self.hdc, switch_r, p.control_stroke, pill_rad, 1.0);
        }

        let thumb_d = scale_dp(12, self.dpi).max(8);
        let pad = (switch_h - thumb_d) / 2;
        let cx = if on {
            switch_r.right - pad - thumb_d / 2
        } else {
            switch_r.left + pad + thumb_d / 2
        };
        let cy = (switch_r.top + switch_r.bottom) / 2;
        let thumb_color = if on { p.accent_fg } else { p.text_muted };
        fill_circle(self.hdc, cx, cy, thumb_d, thumb_color);
    }

    fn button(&mut self, r: RECT, label: &str, primary: bool, hit: SettingsHit, radius: i32) {
        let p = self.palette;
        self.hits.push(HitItem { rect: r, hit });
        if primary {
            fill_round_rect(self.hdc, r, p.accent, radius);
            draw_label(
                self.hdc,
                r,
                label,
                self.fonts.ui_semibold,
                p.accent_fg,
                DT_CENTER,
            );
        } else {
            let bg = if self.pressed == hit {
                p.pressed_bg
            } else if self.hover == hit {
                p.hover_bg
            } else {
                p.tab_active_bg
            };
            fill_and_stroke_round_rect(self.hdc, r, bg, p.control_stroke, radius);
            draw_label(
                self.hdc,
                r,
                label,
                self.fonts.small,
                p.text_primary,
                DT_CENTER,
            );
        }
    }
}

const fn rc(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn draw_label(
    hdc: HDC,
    mut r: RECT,
    text: &str,
    font: windows_sys::Win32::Graphics::Gdi::HFONT,
    color: u32,
    align: u32,
) {
    let w = to_wide(text);
    unsafe {
        SelectObject(hdc, font);
        SetTextColor(hdc, color);
        DrawTextW(
            hdc,
            w.as_ptr(),
            -1,
            &mut r,
            align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}
