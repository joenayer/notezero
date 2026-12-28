//! Anti-aliased Windows 11 Fluent 2 vector drawing via dynamically loaded `gdiplus.dll`
//! with automatic fallback to GDI `RoundRect` / `Ellipse` / `FillRect` if unavailable.

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, CreateSolidBrush, DeleteObject, Ellipse, FillRect, GetStockObject, RoundRect,
    SelectObject, HDC, NULL_BRUSH, PS_SOLID,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::win32::to_wide;

#[path = "fluent_gdi_primitives.rs"]
mod gdi_primitives;

use gdi_primitives::bgr_to_argb;
pub use gdi_primitives::{
    create_child_control, draw_line_color, draw_text_in, fill_solid_rect, BackBuffer,
};

type GpStatus = i32;
type GpGraphics = c_void;
type GpPath = c_void;
type GpBrush = c_void;
type GpPen = c_void;

const SMOOTHING_MODE_ANTI_ALIAS: i32 = 4;
const PIXEL_OFFSET_MODE_HALF: i32 = 4;
const FILL_MODE_ALTERNATE: i32 = 0;
const UNIT_PIXEL: i32 = 2;
const COMBINE_MODE_REPLACE: i32 = 0;

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *const c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

type StartupFn =
    unsafe extern "system" fn(*mut usize, *const GdiplusStartupInput, *mut c_void) -> GpStatus;
type CreateFromHdcFn = unsafe extern "system" fn(HDC, *mut *mut GpGraphics) -> GpStatus;
type DeleteGraphicsFn = unsafe extern "system" fn(*mut GpGraphics) -> GpStatus;
type SetSmoothingModeFn = unsafe extern "system" fn(*mut GpGraphics, i32) -> GpStatus;
type SetPixelOffsetModeFn = unsafe extern "system" fn(*mut GpGraphics, i32) -> GpStatus;
type CreatePathFn = unsafe extern "system" fn(i32, *mut *mut GpPath) -> GpStatus;
type DeletePathFn = unsafe extern "system" fn(*mut GpPath) -> GpStatus;
type AddPathArcFn =
    unsafe extern "system" fn(*mut GpPath, f32, f32, f32, f32, f32, f32) -> GpStatus;
type ClosePathFigureFn = unsafe extern "system" fn(*mut GpPath) -> GpStatus;
type CreateSolidFillFn = unsafe extern "system" fn(u32, *mut *mut GpBrush) -> GpStatus;
type DeleteBrushFn = unsafe extern "system" fn(*mut GpBrush) -> GpStatus;
type CreatePen1Fn = unsafe extern "system" fn(u32, f32, i32, *mut *mut GpPen) -> GpStatus;
type DeletePenFn = unsafe extern "system" fn(*mut GpPen) -> GpStatus;
type FillPathFn = unsafe extern "system" fn(*mut GpGraphics, *mut GpBrush, *mut GpPath) -> GpStatus;
type DrawPathFn = unsafe extern "system" fn(*mut GpGraphics, *mut GpPen, *mut GpPath) -> GpStatus;
type FillEllipseFn =
    unsafe extern "system" fn(*mut GpGraphics, *mut GpBrush, f32, f32, f32, f32) -> GpStatus;
type SetClipPathFn = unsafe extern "system" fn(*mut GpGraphics, *mut GpPath, i32) -> GpStatus;
type ResetClipFn = unsafe extern "system" fn(*mut GpGraphics) -> GpStatus;
type FillRectangleFn =
    unsafe extern "system" fn(*mut GpGraphics, *mut GpBrush, f32, f32, f32, f32) -> GpStatus;

struct GdiPlusApi {
    create_from_hdc: CreateFromHdcFn,
    delete_graphics: DeleteGraphicsFn,
    set_smoothing_mode: SetSmoothingModeFn,
    set_pixel_offset_mode: SetPixelOffsetModeFn,
    create_path: CreatePathFn,
    delete_path: DeletePathFn,
    add_path_arc: AddPathArcFn,
    close_path_figure: ClosePathFigureFn,
    create_solid_fill: CreateSolidFillFn,
    delete_brush: DeleteBrushFn,
    create_pen1: CreatePen1Fn,
    delete_pen: DeletePenFn,
    fill_path: FillPathFn,
    draw_path: DrawPathFn,
    fill_ellipse: FillEllipseFn,
    set_clip_path: SetClipPathFn,
    reset_clip: ResetClipFn,
    fill_rectangle: FillRectangleFn,
}

static GDIPLUS_PTR: AtomicPtr<GdiPlusApi> = AtomicPtr::new(std::ptr::null_mut());

macro_rules! load_sym {
    ($hmod:expr, $name:literal, $ty:ty) => {{
        let sym = unsafe { GetProcAddress($hmod, $name.as_ptr().cast::<u8>()) }?;
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(sym) }
    }};
}

fn load_gdiplus() -> Option<GdiPlusApi> {
    let dll = to_wide("gdiplus.dll");
    let hmod = unsafe { LoadLibraryW(dll.as_ptr()) };
    if hmod.is_null() {
        return None;
    }

    let startup = load_sym!(hmod, c"GdiplusStartup", StartupFn);
    let input = GdiplusStartupInput {
        gdiplus_version: 1,
        debug_event_callback: std::ptr::null(),
        suppress_background_thread: 0,
        suppress_external_codecs: 0,
    };
    let mut token: usize = 0;
    if unsafe { startup(&mut token, &input, std::ptr::null_mut()) } != 0 {
        return None;
    }

    Some(GdiPlusApi {
        create_from_hdc: load_sym!(hmod, c"GdipCreateFromHDC", CreateFromHdcFn),
        delete_graphics: load_sym!(hmod, c"GdipDeleteGraphics", DeleteGraphicsFn),
        set_smoothing_mode: load_sym!(hmod, c"GdipSetSmoothingMode", SetSmoothingModeFn),
        set_pixel_offset_mode: load_sym!(hmod, c"GdipSetPixelOffsetMode", SetPixelOffsetModeFn),
        create_path: load_sym!(hmod, c"GdipCreatePath", CreatePathFn),
        delete_path: load_sym!(hmod, c"GdipDeletePath", DeletePathFn),
        add_path_arc: load_sym!(hmod, c"GdipAddPathArc", AddPathArcFn),
        close_path_figure: load_sym!(hmod, c"GdipClosePathFigure", ClosePathFigureFn),
        create_solid_fill: load_sym!(hmod, c"GdipCreateSolidFill", CreateSolidFillFn),
        delete_brush: load_sym!(hmod, c"GdipDeleteBrush", DeleteBrushFn),
        create_pen1: load_sym!(hmod, c"GdipCreatePen1", CreatePen1Fn),
        delete_pen: load_sym!(hmod, c"GdipDeletePen", DeletePenFn),
        fill_path: load_sym!(hmod, c"GdipFillPath", FillPathFn),
        draw_path: load_sym!(hmod, c"GdipDrawPath", DrawPathFn),
        fill_ellipse: load_sym!(hmod, c"GdipFillEllipse", FillEllipseFn),
        set_clip_path: load_sym!(hmod, c"GdipSetClipPath", SetClipPathFn),
        reset_clip: load_sym!(hmod, c"GdipResetClip", ResetClipFn),
        fill_rectangle: load_sym!(hmod, c"GdipFillRectangle", FillRectangleFn),
    })
}

fn api() -> Option<&'static GdiPlusApi> {
    let failed = std::ptr::dangling_mut::<GdiPlusApi>();
    let mut p = GDIPLUS_PTR.load(Ordering::Acquire);
    if p.is_null() {
        let next = load_gdiplus().map_or(failed, |a| Box::into_raw(Box::new(a)));
        p = match GDIPLUS_PTR.compare_exchange(
            std::ptr::null_mut(),
            next,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => next,
            Err(existing) => {
                if next != failed {
                    unsafe { drop(Box::from_raw(next)) };
                }
                existing
            }
        };
    }
    (p != failed).then(|| unsafe { &*p })
}

struct ScopedGraphics<'a> {
    api: &'a GdiPlusApi,
    raw: *mut GpGraphics,
}

impl<'a> ScopedGraphics<'a> {
    fn from_hdc(api: &'a GdiPlusApi, hdc: HDC) -> Option<Self> {
        let mut raw: *mut GpGraphics = std::ptr::null_mut();
        if unsafe { (api.create_from_hdc)(hdc, &mut raw) } != 0 || raw.is_null() {
            return None;
        }
        unsafe {
            let _ = (api.set_smoothing_mode)(raw, SMOOTHING_MODE_ANTI_ALIAS);
            let _ = (api.set_pixel_offset_mode)(raw, PIXEL_OFFSET_MODE_HALF);
        }
        Some(Self { api, raw })
    }
}

impl Drop for ScopedGraphics<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.delete_graphics)(self.raw);
        }
    }
}

struct ScopedPath<'a> {
    api: &'a GdiPlusApi,
    raw: *mut GpPath,
}

impl<'a> ScopedPath<'a> {
    fn round_rect(
        api: &'a GdiPlusApi,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
    ) -> Option<Self> {
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let mut raw: *mut GpPath = std::ptr::null_mut();
        if unsafe { (api.create_path)(FILL_MODE_ALTERNATE, &mut raw) } != 0 || raw.is_null() {
            return None;
        }
        let max_r = (w * 0.5).min(h * 0.5).max(0.5);
        let r = radius.max(0.5).min(max_r);
        let d = r * 2.0;
        unsafe {
            let _ = (api.add_path_arc)(raw, x, y, d, d, 180.0, 90.0);
            let _ = (api.add_path_arc)(raw, x + w - d, y, d, d, 270.0, 90.0);
            let _ = (api.add_path_arc)(raw, x + w - d, y + h - d, d, d, 0.0, 90.0);
            let _ = (api.add_path_arc)(raw, x, y + h - d, d, d, 90.0, 90.0);
            let _ = (api.close_path_figure)(raw);
        }
        Some(Self { api, raw })
    }
}

impl Drop for ScopedPath<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.delete_path)(self.raw);
        }
    }
}

struct ScopedBrush<'a> {
    api: &'a GdiPlusApi,
    raw: *mut GpBrush,
}

impl<'a> ScopedBrush<'a> {
    fn solid(api: &'a GdiPlusApi, bgr: u32) -> Option<Self> {
        let mut raw: *mut GpBrush = std::ptr::null_mut();
        if unsafe { (api.create_solid_fill)(bgr_to_argb(bgr, 255), &mut raw) } != 0 || raw.is_null()
        {
            return None;
        }
        Some(Self { api, raw })
    }
}

impl Drop for ScopedBrush<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.delete_brush)(self.raw);
        }
    }
}

struct ScopedPen<'a> {
    api: &'a GdiPlusApi,
    raw: *mut GpPen,
}

impl<'a> ScopedPen<'a> {
    fn solid(api: &'a GdiPlusApi, bgr: u32, width: f32) -> Option<Self> {
        let mut raw: *mut GpPen = std::ptr::null_mut();
        if unsafe { (api.create_pen1)(bgr_to_argb(bgr, 255), width, UNIT_PIXEL, &mut raw) } != 0
            || raw.is_null()
        {
            return None;
        }
        Some(Self { api, raw })
    }
}

impl Drop for ScopedPen<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.delete_pen)(self.raw);
        }
    }
}

/// Draws a smooth anti-aliased filled rounded rectangle, falling back to GDI `RoundRect`.
pub fn fill_round_rect(hdc: HDC, r: RECT, fill: u32, radius: i32) {
    let w = (r.right - r.left) as f32;
    let h = (r.bottom - r.top) as f32;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    if let Some(gp) = api() {
        if let (Some(g), Some(path), Some(brush)) = (
            ScopedGraphics::from_hdc(gp, hdc),
            ScopedPath::round_rect(gp, r.left as f32, r.top as f32, w, h, radius.max(1) as f32),
            ScopedBrush::solid(gp, fill),
        ) {
            unsafe {
                let _ = (gp.fill_path)(g.raw, brush.raw, path.raw);
            }
            return;
        }
    }
    gdi_round_rect(hdc, r, Some(fill), Some(fill), radius);
}

/// Draws a smooth anti-aliased stroked rounded rectangle, falling back to GDI `RoundRect`.
pub fn stroke_round_rect(hdc: HDC, r: RECT, stroke: u32, radius: i32, width: f32) {
    let w = (r.right - r.left) as f32;
    let h = (r.bottom - r.top) as f32;
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    let inset = width * 0.5;
    if let Some(gp) = api() {
        if let (Some(g), Some(path), Some(pen)) = (
            ScopedGraphics::from_hdc(gp, hdc),
            ScopedPath::round_rect(
                gp,
                r.left as f32 + inset,
                r.top as f32 + inset,
                (w - width).max(1.0),
                (h - width).max(1.0),
                radius.max(1) as f32,
            ),
            ScopedPen::solid(gp, stroke, width),
        ) {
            unsafe {
                let _ = (gp.draw_path)(g.raw, pen.raw, path.raw);
            }
            return;
        }
    }
    gdi_round_rect(hdc, r, None, Some(stroke), radius);
}

/// Draws a smooth anti-aliased filled and 1px-stroked rounded rectangle.
pub fn fill_and_stroke_round_rect(hdc: HDC, r: RECT, fill: u32, stroke: u32, radius: i32) {
    let w = (r.right - r.left) as f32;
    let h = (r.bottom - r.top) as f32;
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    if let Some(gp) = api() {
        if let (Some(g), Some(fill_path), Some(stroke_path), Some(brush), Some(pen)) = (
            ScopedGraphics::from_hdc(gp, hdc),
            ScopedPath::round_rect(gp, r.left as f32, r.top as f32, w, h, radius.max(1) as f32),
            ScopedPath::round_rect(
                gp,
                r.left as f32 + 0.5,
                r.top as f32 + 0.5,
                (w - 1.0).max(1.0),
                (h - 1.0).max(1.0),
                radius.max(1) as f32,
            ),
            ScopedBrush::solid(gp, fill),
            ScopedPen::solid(gp, stroke, 1.0),
        ) {
            unsafe {
                let _ = (gp.fill_path)(g.raw, brush.raw, fill_path.raw);
                let _ = (gp.draw_path)(g.raw, pen.raw, stroke_path.raw);
            }
            return;
        }
    }
    gdi_round_rect(hdc, r, Some(fill), Some(stroke), radius);
}

/// Draws a crisp anti-aliased filled circle centered at `(cx, cy)` with pixel `diameter`.
pub fn fill_circle(hdc: HDC, cx: i32, cy: i32, diameter: i32, fill: u32) {
    let d = diameter.max(2);
    let x = cx - d / 2;
    let y = cy - d / 2;
    if let Some(gp) = api() {
        if let (Some(g), Some(brush)) = (
            ScopedGraphics::from_hdc(gp, hdc),
            ScopedBrush::solid(gp, fill),
        ) {
            unsafe {
                let _ = (gp.fill_ellipse)(g.raw, brush.raw, x as f32, y as f32, d as f32, d as f32);
            }
            return;
        }
    }
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, fill);
        let brush = CreateSolidBrush(fill);
        let op = SelectObject(hdc, pen);
        let ob = SelectObject(hdc, brush);
        Ellipse(hdc, x, y, x + d, y + d);
        SelectObject(hdc, op);
        SelectObject(hdc, ob);
        DeleteObject(pen);
        DeleteObject(brush);
    }
}

/// Fills a left accent bar clipped cleanly to a card's rounded-rectangle boundary.
pub fn fill_clipped_left_accent(
    hdc: HDC,
    card_rect: RECT,
    radius: i32,
    accent_width: i32,
    accent_color: u32,
) {
    let w = (card_rect.right - card_rect.left) as f32;
    let h = (card_rect.bottom - card_rect.top) as f32;
    let aw = accent_width.max(2) as f32;
    if w <= 1.0 || h <= 1.0 {
        return;
    }
    if let Some(gp) = api() {
        if let (Some(g), Some(path), Some(brush)) = (
            ScopedGraphics::from_hdc(gp, hdc),
            ScopedPath::round_rect(
                gp,
                card_rect.left as f32,
                card_rect.top as f32,
                w,
                h,
                radius.max(1) as f32,
            ),
            ScopedBrush::solid(gp, accent_color),
        ) {
            unsafe {
                let _ = (gp.set_clip_path)(g.raw, path.raw, COMBINE_MODE_REPLACE);
                let _ = (gp.fill_rectangle)(
                    g.raw,
                    brush.raw,
                    card_rect.left as f32,
                    card_rect.top as f32,
                    aw,
                    h,
                );
                let _ = (gp.reset_clip)(g.raw);
            }
            return;
        }
    }
    let bar = RECT {
        left: card_rect.left,
        top: card_rect.top + 2,
        right: card_rect.left + accent_width.max(2),
        bottom: card_rect.bottom - 2,
    };
    unsafe {
        let brush = CreateSolidBrush(accent_color);
        FillRect(hdc, &bar, brush);
        DeleteObject(brush);
    }
}

fn gdi_round_rect(hdc: HDC, r: RECT, fill: Option<u32>, stroke: Option<u32>, radius: i32) {
    let diam = (radius.max(1)) * 2;
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, stroke.or(fill).unwrap_or(0));
        let op = SelectObject(hdc, pen);
        if let Some(fill_color) = fill {
            let brush = CreateSolidBrush(fill_color);
            let ob = SelectObject(hdc, brush);
            RoundRect(hdc, r.left, r.top, r.right, r.bottom, diam, diam);
            SelectObject(hdc, ob);
            DeleteObject(brush);
        } else {
            let ob = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            RoundRect(hdc, r.left, r.top, r.right, r.bottom, diam, diam);
            SelectObject(hdc, ob);
        }
        SelectObject(hdc, op);
        DeleteObject(pen);
    }
}
