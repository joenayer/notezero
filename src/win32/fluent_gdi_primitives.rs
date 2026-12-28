//! Win32 GDI drawing primitives, off-screen ClearType `BackBuffer`, child-control
//! factory, and BGR->ARGB color conversion helper extracted from `fluent_draw.rs`.

use windows_sys::Win32::Foundation::{HINSTANCE, HWND, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush, DeleteDC,
    DeleteObject, DrawTextW, FillRect, LineTo, MoveToEx, SelectObject, SetTextColor, HBITMAP, HDC,
    HFONT, HGDIOBJ, PS_SOLID, SRCCOPY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SendMessageW, HMENU, WM_SETFONT,
};

use crate::win32::to_wide;

/// Converts a Win32 BGR palette color (`0x00BBGGRR`) into a GDI+ ARGB color (`0xAARRGGBB`).
#[inline]
pub(super) fn bgr_to_argb(bgr: u32, alpha: u8) -> u32 {
    let r = bgr & 0xFF;
    let g = (bgr >> 8) & 0xFF;
    let b = (bgr >> 16) & 0xFF;
    (u32::from(alpha) << 24) | (r << 16) | (g << 8) | b
}

/// Fills a rectangle with a solid Win32 COLORREF brush, freeing the brush immediately.
#[inline(never)]
pub unsafe fn fill_solid_rect(hdc: HDC, rect: &RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(hdc, rect, brush);
    DeleteObject(brush);
}

/// Draws a 1px solid line between `(x1, y1)` and `(x2, y2)` with `color`.
#[inline(never)]
pub unsafe fn draw_line_color(hdc: HDC, x1: i32, y1: i32, x2: i32, y2: i32, color: u32) {
    let pen = CreatePen(PS_SOLID, 1, color);
    let old = SelectObject(hdc, pen);
    MoveToEx(hdc, x1, y1, std::ptr::null_mut());
    LineTo(hdc, x2, y2);
    SelectObject(hdc, old);
    DeleteObject(pen);
}

/// Selects `font` (when non-null), sets `color`, converts `text` to UTF-16, and draws into `rect`.
#[inline(never)]
pub unsafe fn draw_text_in(
    hdc: HDC,
    font: HFONT,
    color: u32,
    text: &str,
    rect: &mut RECT,
    flags: u32,
) {
    if !font.is_null() {
        SelectObject(hdc, font);
    }
    SetTextColor(hdc, color);
    let wide = to_wide(text);
    DrawTextW(hdc, wide.as_ptr(), -1, rect, flags);
}

/// Shared off-screen GDI back-buffer for flicker-free ClearType painting.
pub struct BackBuffer {
    pub dc: HDC,
    target: HDC,
    bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl BackBuffer {
    #[inline(never)]
    pub unsafe fn begin(hdc: HDC, rect: RECT) -> Self {
        let w = (rect.right - rect.left).max(1);
        let h = (rect.bottom - rect.top).max(1);
        let dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(dc, bmp);
        Self {
            dc,
            target: hdc,
            bmp,
            old_bmp,
            x: rect.left,
            y: rect.top,
            w,
            h,
        }
    }

    #[inline(never)]
    pub unsafe fn present(self) {
        BitBlt(
            self.target,
            self.x,
            self.y,
            self.w,
            self.h,
            self.dc,
            0,
            0,
            SRCCOPY,
        );
        SelectObject(self.dc, self.old_bmp);
        DeleteObject(self.bmp);
        DeleteDC(self.dc);
    }
}

/// Creates a Win32 child control with UTF-16 class/text and applies `font` when non-null.
#[inline(never)]
pub unsafe fn create_child_control(
    class_text: (&str, &str),
    style: u32,
    xywh: [i32; 4],
    parent: HWND,
    id: usize,
    hinst: HINSTANCE,
    font: HFONT,
) -> HWND {
    let cls = to_wide(class_text.0);
    let txt = to_wide(class_text.1);
    let hwnd = CreateWindowExW(
        0,
        cls.as_ptr(),
        txt.as_ptr(),
        style,
        xywh[0],
        xywh[1],
        xywh[2],
        xywh[3],
        parent,
        id as HMENU,
        hinst,
        std::ptr::null(),
    );
    if !font.is_null() {
        SendMessageW(hwnd, WM_SETFONT, font as WPARAM, 1);
    }
    hwnd
}

#[cfg(test)]
mod tests {
    use super::bgr_to_argb;

    #[test]
    fn rule_159_win32_bgr_to_argb_channel_swap_and_alpha() {
        let bgr = (0x33u32 << 16) | (0x22u32 << 8) | 0x11u32;
        let expected_opaque = (0xFFu32 << 24) | (0x11u32 << 16) | (0x22u32 << 8) | 0x33u32;
        assert_eq!(bgr_to_argb(bgr, 255), expected_opaque);
        let expected_semi = (0x80u32 << 24) | (0x11u32 << 16) | (0x22u32 << 8) | 0x33u32;
        assert_eq!(bgr_to_argb(bgr, 128), expected_semi);
        // Upper byte of COLORREF input is ignored and replaced by `alpha`.
        assert_eq!(
            bgr_to_argb(bgr | (0xAAu32 << 24), 0),
            (0x11u32 << 16) | (0x22u32 << 8) | 0x33u32
        );
    }
}
