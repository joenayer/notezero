//! Owner-drawn Fluent 2 dark-mode-aware Command Bar (`File`, `Edit`, `View`, `Encoding`, `Help`,
//! plus right-aligned Settings gear `\u{E713}`) replacing the classic white Win32 `HMENU` bar.

use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, ClientToScreen, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen,
    CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, FillRect, LineTo, MoveToEx, RoundRect,
    SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HDC, PS_SOLID,
    SRCCOPY, TRANSPARENT,
};

use crate::win32::theme::{Palette, UiFonts};
use crate::win32::to_wide;
use notezero::core::design_tokens::{scale_dp, LayoutMetrics};

const GLYPH_SETTINGS: &str = "\u{E713}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandMenu {
    File,
    Edit,
    View,
    Encoding,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommandBarHit {
    #[default]
    None,
    Menu(CommandMenu),
    Settings,
}

#[derive(Default)]
pub struct CommandBarState {
    pub hover: CommandBarHit,
    pub pressed: CommandBarHit,
}

struct CommandBarLayout {
    menus: [(CommandMenu, &'static str, RECT); 5],
    settings_rect: RECT,
}

fn compute_layout(rect: RECT, metrics: &LayoutMetrics) -> CommandBarLayout {
    let dpi = metrics.dpi;
    let pad_x = scale_dp(8, dpi);
    let gap = scale_dp(2, dpi);
    let btn_h = metrics.min_hit_target.min((rect.bottom - rect.top).max(1));
    let btn_top = rect.top + ((rect.bottom - rect.top) - btn_h) / 2;
    let btn_bottom = btn_top + btn_h;

    let settings_w = metrics.min_hit_target;
    let settings_rect = RECT {
        left: (rect.right - pad_x - settings_w).max(rect.left + pad_x),
        top: btn_top,
        right: rect.right - pad_x,
        bottom: btn_bottom,
    };

    let specs: [(CommandMenu, &'static str, i32); 5] = [
        (CommandMenu::File, "File", 44),
        (CommandMenu::Edit, "Edit", 46),
        (CommandMenu::View, "View", 50),
        (CommandMenu::Encoding, "Encoding", 76),
        (CommandMenu::Help, "Help", 48),
    ];

    let mut x = rect.left + pad_x;
    let mut rects = [RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    }; 5];
    for (idx, (_, _, w_dp)) in specs.iter().enumerate() {
        let bw = scale_dp(*w_dp, dpi).max(metrics.min_hit_target);
        let right = (x + bw).min(settings_rect.left - gap);
        rects[idx] = RECT {
            left: x,
            top: btn_top,
            right: right.max(x),
            bottom: btn_bottom,
        };
        x += bw + gap;
    }

    CommandBarLayout {
        menus: [
            (specs[0].0, specs[0].1, rects[0]),
            (specs[1].0, specs[1].1, rects[1]),
            (specs[2].0, specs[2].1, rects[2]),
            (specs[3].0, specs[3].1, rects[3]),
            (specs[4].0, specs[4].1, rects[4]),
        ],
        settings_rect,
    }
}

fn pt_in_rect(r: RECT, x: i32, y: i32) -> bool {
    r.right > r.left && x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Hit-tests `(x, y)` in client coordinates against the Fluent 2 Command Bar.
pub fn hit_test_command_bar(rect: RECT, metrics: &LayoutMetrics, x: i32, y: i32) -> CommandBarHit {
    if !pt_in_rect(rect, x, y) {
        return CommandBarHit::None;
    }
    let layout = compute_layout(rect, metrics);
    if pt_in_rect(layout.settings_rect, x, y) {
        return CommandBarHit::Settings;
    }
    for (menu, _, r) in layout.menus {
        if pt_in_rect(r, x, y) {
            return CommandBarHit::Menu(menu);
        }
    }
    CommandBarHit::None
}

/// Returns the screen-coordinate anchor point immediately below a command bar menu trigger.
pub fn menu_anchor_screen_point(
    hwnd: HWND,
    rect: RECT,
    metrics: &LayoutMetrics,
    which: CommandMenu,
) -> POINT {
    let layout = compute_layout(rect, metrics);
    let mut pt = POINT {
        x: rect.left,
        y: rect.bottom,
    };
    for (menu, _, r) in layout.menus {
        if menu == which {
            pt.x = r.left;
            pt.y = r.bottom;
            break;
        }
    }
    unsafe {
        ClientToScreen(hwnd, &mut pt);
    }
    pt
}

/// Returns tooltip text for interactive command bar icon buttons.
pub fn command_bar_tooltip(hit: CommandBarHit) -> Option<&'static str> {
    match hit {
        CommandBarHit::Settings => Some("Settings"),
        _ => None,
    }
}

/// Double-buffered ClearType GDI paint of the Fluent 2 Command Bar.
pub fn paint_command_bar(
    hdc: HDC,
    rect: RECT,
    state: &CommandBarState,
    palette: &Palette,
    fonts: &UiFonts,
    metrics: &LayoutMetrics,
) {
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    let local = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let layout = compute_layout(local, metrics);
    let radius = scale_dp(6, metrics.dpi);

    unsafe {
        let mem_dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, bmp);

        let bg_brush = CreateSolidBrush(palette.surface_bg);
        FillRect(mem_dc, &local, bg_brush);
        DeleteObject(bg_brush);
        SetBkMode(mem_dc, TRANSPARENT as i32);

        let old_font = SelectObject(mem_dc, fonts.ui);
        for (menu, label, mut r) in layout.menus {
            if r.right <= r.left + 4 {
                continue;
            }
            let hit = CommandBarHit::Menu(menu);
            let pill_bg = if state.pressed == hit {
                Some(palette.pressed_bg)
            } else if state.hover == hit {
                Some(palette.hover_bg)
            } else {
                None
            };
            if let Some(color) = pill_bg {
                let pen = CreatePen(PS_SOLID, 1, color);
                let brush = CreateSolidBrush(color);
                let op = SelectObject(mem_dc, pen);
                let ob = SelectObject(mem_dc, brush);
                RoundRect(mem_dc, r.left, r.top, r.right, r.bottom, radius, radius);
                SelectObject(mem_dc, op);
                SelectObject(mem_dc, ob);
                DeleteObject(pen);
                DeleteObject(brush);
            }
            SetTextColor(mem_dc, palette.text_primary);
            let lw = to_wide(label);
            DrawTextW(
                mem_dc,
                lw.as_ptr(),
                -1,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Right-aligned Settings gear icon
        let mut sr = layout.settings_rect;
        if sr.right > sr.left + 4 {
            let pill_bg = if state.pressed == CommandBarHit::Settings {
                Some(palette.pressed_bg)
            } else if state.hover == CommandBarHit::Settings {
                Some(palette.hover_bg)
            } else {
                None
            };
            if let Some(color) = pill_bg {
                let pen = CreatePen(PS_SOLID, 1, color);
                let brush = CreateSolidBrush(color);
                let op = SelectObject(mem_dc, pen);
                let ob = SelectObject(mem_dc, brush);
                RoundRect(mem_dc, sr.left, sr.top, sr.right, sr.bottom, radius, radius);
                SelectObject(mem_dc, op);
                SelectObject(mem_dc, ob);
                DeleteObject(pen);
                DeleteObject(brush);
            }
            SelectObject(mem_dc, fonts.icon);
            SetTextColor(mem_dc, palette.text_primary);
            let gw = to_wide(GLYPH_SETTINGS);
            DrawTextW(
                mem_dc,
                gw.as_ptr(),
                -1,
                &mut sr,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        // Bottom hairline divider
        let border_pen = CreatePen(PS_SOLID, 1, palette.border);
        let old_p = SelectObject(mem_dc, border_pen);
        MoveToEx(mem_dc, 0, h - 1, std::ptr::null_mut());
        LineTo(mem_dc, w, h - 1);
        SelectObject(mem_dc, old_p);
        DeleteObject(border_pen);

        SelectObject(mem_dc, old_font);
        BitBlt(hdc, rect.left, rect.top, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mem_dc);
    }
}
