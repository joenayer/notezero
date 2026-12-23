//! Win32 Reader View local bitmap rendering (`StretchDIBits`) and `CF_DIB` Markdown image paste
//! (#98 Slice 2). Zero hardcoded colors — every frame/caption color derives from `Palette`.

use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Graphics::Gdi::{
    CreatePen, DeleteObject, LineTo, MoveToEx, SelectObject, SetBrushOrgEx, SetStretchBltMode,
    StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, PS_DASH,
    PS_SOLID, SRCCOPY,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Controls::EM_REPLACESEL;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use notezero::core::design_tokens::scale_dp;
use notezero::core::md_live::is_markdown_path;
use notezero::core::mermaid_svg::{arrow_head_points, parse_mermaid_alert_scene};
use notezero::core::reader::{DocBlock, DocFormat};
use notezero::core::reader_image::{
    dib_to_rgba, fit_image_box, load_local_image, resolve_local_image_path, save_pasted_png,
    DecodedImage, MAX_DIB_BYTES,
};

use crate::win32::app::{AppState, StatusNotice};
use crate::win32::reader_view::PaintCtx;
use crate::win32::to_wide;

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const MAX_CACHE_IMAGES: usize = 16;
const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_READER_IMG_HEIGHT_DP: i32 = 520;

/// Pre-blended BGRA bitmap ready for top-down `StretchDIBits`.
pub(crate) struct CachedReaderBitmap {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
}

/// Bounded LRU cache of decoded Reader View bitmaps (zero `HashMap` per repo guardrail).
/// Tracks file `(mtime, len)` stamps so modified or newly-created images refresh automatically.
#[derive(Default)]
pub(crate) struct ReaderImageCache {
    doc_path: Option<String>,
    bg_color: u32,
    entries: Vec<(String, (u64, u64), CachedReaderBitmap)>,
    total_bytes: usize,
}

fn file_stamp(doc_path: Option<&str>, url: &str) -> Option<(u64, u64)> {
    let path = resolve_local_image_path(doc_path, url)?;
    let meta = std::fs::metadata(&path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| {
            d.as_secs() ^ (d.subsec_nanos() as u64).rotate_left(32)
        });
    Some((mtime, meta.len()))
}

impl ReaderImageCache {
    pub(crate) fn is_fresh(&self, doc_path: Option<&str>) -> bool {
        if self.entries.is_empty() {
            return true;
        }
        if self.doc_path.as_deref() != doc_path {
            return false;
        }
        self.entries
            .iter()
            .all(|(url, stamp, _)| file_stamp(doc_path, url) == Some(*stamp))
    }

    pub(crate) fn get_or_load(
        &mut self,
        doc_path: Option<&str>,
        url: &str,
        bg_color: u32,
    ) -> Option<&CachedReaderBitmap> {
        if self.doc_path.as_deref() != doc_path || self.bg_color != bg_color {
            self.doc_path = doc_path.map(str::to_owned);
            self.bg_color = bg_color;
            self.entries.clear();
            self.total_bytes = 0;
        }
        let stamp = file_stamp(doc_path, url)?;
        if let Some(pos) = self.entries.iter().position(|(k, _, _)| k == url) {
            if self.entries[pos].1 == stamp {
                let item = self.entries.remove(pos);
                self.entries.push(item);
                return self.entries.last().map(|(_, _, v)| v);
            }
            let (_, _, old) = self.entries.remove(pos);
            self.total_bytes = self.total_bytes.saturating_sub(old.bgra.len());
        }
        let loaded = load_local_image(doc_path, url)
            .ok()
            .map(|img| rgba_to_blended_bgra(&img, bg_color))?;
        let added_bytes = loaded.bgra.len();
        while (self.entries.len() >= MAX_CACHE_IMAGES
            || self.total_bytes.saturating_add(added_bytes) > MAX_CACHE_BYTES)
            && !self.entries.is_empty()
        {
            let (_, _, old) = self.entries.remove(0);
            self.total_bytes = self.total_bytes.saturating_sub(old.bgra.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(added_bytes);
        self.entries.push((url.to_owned(), stamp, loaded));
        self.entries.last().map(|(_, _, v)| v)
    }
}

/// Alpha-blends RGBA8 onto Win32 `COLORREF` (`0x00BBGGRR`) and outputs BGRA8 for `StretchDIBits`.
pub(crate) fn rgba_to_blended_bgra(img: &DecodedImage, bg_color: u32) -> CachedReaderBitmap {
    let bg_r = bg_color & 0xFF;
    let bg_g = (bg_color >> 8) & 0xFF;
    let bg_b = (bg_color >> 16) & 0xFF;
    let mut bgra = Vec::with_capacity(img.rgba.len());
    let mut i = 0usize;
    while i + 4 <= img.rgba.len() {
        let a = img.rgba[i + 3] as u32;
        let inv = 255 - a;
        let r = (img.rgba[i] as u32 * a + bg_r * inv + 127) / 255;
        let g = (img.rgba[i + 1] as u32 * a + bg_g * inv + 127) / 255;
        let b = (img.rgba[i + 2] as u32 * a + bg_b * inv + 127) / 255;
        bgra.push(b as u8);
        bgra.push(g as u8);
        bgra.push(r as u8);
        bgra.push(255);
        i += 4;
    }
    CachedReaderBitmap {
        width: img.width,
        height: img.height,
        bgra,
    }
}

/// Measures and (when `!ctx.dry_run`) draws a local Markdown image in Win32 Reader View.
/// Returns `Some(next_y)` on success, or `None` to fall back to the `[img: alt]` placeholder.
pub(crate) fn render_standalone_image(
    ctx: &mut PaintCtx<'_>,
    alt: &str,
    url: &str,
    left: i32,
    y: i32,
    max_w: i32,
) -> Option<i32> {
    let dpi = ctx.dpi;
    let max_h = scale_dp(MAX_READER_IMG_HEIGHT_DP, dpi).max(1) as u32;
    let avail_w = max_w.max(1) as u32;
    let (bmp_w, bmp_h, draw_w, draw_h, bgra_ptr) = {
        let bmp = ctx
            .image_cache
            .get_or_load(ctx.doc_path, url, ctx.palette.window_bg)?;
        let (dw, dh) = fit_image_box(bmp.width, bmp.height, avail_w, max_h);
        if dw == 0 || dh == 0 {
            return None;
        }
        (
            bmp.width,
            bmp.height,
            dw as i32,
            dh as i32,
            bmp.bgra.as_ptr(),
        )
    };
    let pad = scale_dp(4, dpi);
    if !ctx.dry_run && !bgra_ptr.is_null() {
        let sy = y - ctx.scroll_y;
        if sy + draw_h + pad * 2 >= 0 && sy <= ctx.view_h {
            ctx.draw_round_card(
                left,
                y,
                left + draw_w + pad * 2,
                y + draw_h + pad * 2,
                ctx.palette.window_bg,
                ctx.palette.border,
            );
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: bmp_w as i32,
                    biHeight: -(bmp_h as i32), // top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [windows_sys::Win32::Graphics::Gdi::RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };
            unsafe {
                SetStretchBltMode(ctx.dc, HALFTONE);
                SetBrushOrgEx(ctx.dc, 0, 0, std::ptr::null_mut());
                StretchDIBits(
                    ctx.dc,
                    left + pad,
                    sy + pad,
                    draw_w,
                    draw_h,
                    0,
                    0,
                    bmp_w as i32,
                    bmp_h as i32,
                    bgra_ptr.cast(),
                    &bmi,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
        }
    }

    let mut next_y = y + draw_h + pad * 2 + scale_dp(6, dpi);
    if !alt.is_empty() {
        let (_, cap_h) = ctx.measure(alt, ctx.fonts.small);
        ctx.draw_text_at(left, next_y, alt, ctx.fonts.small, ctx.palette.text_muted);
        next_y += cap_h + scale_dp(4, dpi);
    }
    Some(next_y + scale_dp(8, dpi))
}

#[inline(always)]
unsafe fn gdi_seg(dc: windows_sys::Win32::Graphics::Gdi::HDC, x1: i32, y1: i32, x2: i32, y2: i32) {
    MoveToEx(dc, x1, y1, std::ptr::null_mut());
    LineTo(dc, x2, y2);
}

struct SceneScale {
    l: i32,
    t: i32,
    w: i32,
    h: i32,
    dw: i32,
    dh: i32,
}

impl SceneScale {
    #[inline(always)]
    fn pt(&self, vx: i32, vy: i32) -> (i32, i32) {
        (
            self.l + (vx * self.w) / self.dw,
            self.t + (vy * self.h) / self.dh,
        )
    }
}

#[inline(never)]
fn draw_mermaid_text(
    ctx: &PaintCtx<'_>,
    x: i32,
    y: i32,
    text: &str,
    max_px: i32,
    center: bool,
    color: u32,
) {
    let fit = ctx.clip_with_ellipsis(text, ctx.fonts.small, max_px.max(1));
    let dx = if center {
        let (lw, _) = ctx.measure(&fit, ctx.fonts.small);
        x - lw / 2
    } else {
        x
    };
    ctx.draw_text_at(dx, y, &fit, ctx.fonts.small, color);
}

/// Renders a Mermaid diagram `DocBlock::Alert` natively with ClearType GDI vectors & text
/// in Win32 Reader View. Skips painting during `ctx.dry_run` layout measurement.
#[inline(never)]
pub(crate) fn try_render_mermaid_block(
    ctx: &mut PaintCtx<'_>,
    blocks: &[DocBlock],
    left: i32,
    y: i32,
    max_w: i32,
) -> Option<i32> {
    let scene = parse_mermaid_alert_scene(blocks)?;
    let dpi = ctx.dpi;
    let pad6 = scale_dp(6, dpi);
    let raw_w = scale_dp(scene.width as i32, dpi).max(1);
    let raw_h = scale_dp(scene.height as i32, dpi).max(1);
    let sw = raw_w.min(max_w.max(1));
    let sh = (raw_h.saturating_mul(sw) / raw_w).max(1);
    let sc = SceneScale {
        l: left,
        t: y,
        w: sw,
        h: sh,
        dw: (scene.width as i32).max(1),
        dh: (scene.height as i32).max(1),
    };

    if !ctx.dry_run && y - ctx.scroll_y + sh >= 0 && y - ctx.scroll_y <= ctx.view_h {
        ctx.draw_round_card(
            left,
            y,
            left + sw,
            y + sh,
            ctx.palette.code_bg,
            ctx.palette.border,
        );
        draw_mermaid_text(
            ctx,
            left + pad6 * 2,
            y + pad6,
            &scene.title,
            sw - pad6 * 4,
            false,
            ctx.palette.text_muted,
        );
        unsafe {
            let dash_pen = CreatePen(PS_DASH, 1, ctx.palette.border);
            let solid_pen = CreatePen(PS_SOLID, 1, ctx.palette.accent);
            let old = SelectObject(ctx.dc, solid_pen);
            for ar in &scene.arrows {
                SelectObject(ctx.dc, if ar.dashed { dash_pen } else { solid_pen });
                let (x1, y1) = sc.pt(ar.x1, ar.y1);
                let (x2, y2) = sc.pt(ar.x2, ar.y2);
                gdi_seg(ctx.dc, x1, y1 - ctx.scroll_y, x2, y2 - ctx.scroll_y);
                if !ar.dashed {
                    let [_, p1, p2] = arrow_head_points(ar.x1, ar.y1, ar.x2, ar.y2);
                    for p in [p1, p2] {
                        let (px, py) = sc.pt(p.0, p.1);
                        gdi_seg(ctx.dc, x2, y2 - ctx.scroll_y, px, py - ctx.scroll_y);
                    }
                    if let Some(lbl) = &ar.label {
                        let lo = left + pad6;
                        let hi = (left + sw - pad6).max(lo);
                        let mx = ((x1 + x2) / 2).clamp(lo, hi);
                        draw_mermaid_text(
                            ctx,
                            mx,
                            (y1 + y2) / 2 - pad6 * 2,
                            lbl,
                            (x2 - x1).abs().max(sw / 3).min((sw - pad6 * 2).max(1)),
                            true,
                            ctx.palette.text_muted,
                        );
                    }
                }
            }
            SelectObject(ctx.dc, old);
            DeleteObject(dash_pen);
            DeleteObject(solid_pen);
        }
        for bx in &scene.boxes {
            let (fill, stroke, tfg) = if bx.accent {
                (
                    ctx.palette.accent,
                    ctx.palette.accent,
                    ctx.palette.accent_fg,
                )
            } else {
                (
                    ctx.palette.pane_bg,
                    ctx.palette.border,
                    ctx.palette.text_primary,
                )
            };
            let (x1, y1) = sc.pt(bx.x, bx.y);
            let (x2, y2) = sc.pt(bx.x + bx.w, bx.y + bx.h);
            ctx.draw_round_card(x1, y1, x2, y2, fill, stroke);
            draw_mermaid_text(
                ctx,
                x1 + pad6,
                y1 + pad6,
                &bx.label,
                x2 - x1 - pad6 * 2,
                false,
                tfg,
            );
        }
    }
    Some(y + sh + pad6 * 2)
}

/// Renders a 2D visual LaTeX display math block (`$$...$$`) via native Win32 GDI.
pub(crate) fn render_math_block(
    ctx: &mut PaintCtx<'_>,
    latex: &str,
    left: i32,
    y: i32,
    max_w: i32,
) -> i32 {
    let scene = notezero::core::reader_math_visual::layout_math_scene(latex);
    let dpi = ctx.dpi;
    let pad6 = scale_dp(6, dpi);
    let raw_w = scale_dp(scene.width as i32, dpi).max(1);
    let raw_h = scale_dp(scene.height as i32, dpi).max(1);
    let sw = raw_w.min(max_w.max(1));
    let sh = (raw_h.saturating_mul(sw) / raw_w).max(1);
    let box_left = left + ((max_w - sw) / 2).max(0);
    let sc = SceneScale {
        l: box_left,
        t: y,
        w: sw,
        h: sh,
        dw: (scene.width as i32).max(1),
        dh: (scene.height as i32).max(1),
    };
    if !ctx.dry_run && y - ctx.scroll_y + sh >= 0 && y - ctx.scroll_y <= ctx.view_h {
        ctx.draw_round_card(
            box_left,
            y,
            box_left + sw,
            y + sh,
            ctx.palette.code_bg,
            ctx.palette.border,
        );
        unsafe {
            for seg in &scene.segs {
                let (x1, y1) = sc.pt(seg.x1, seg.y1);
                let (x2, y2) = sc.pt(seg.x2, seg.y2);
                crate::win32::fluent_draw::draw_line_color(
                    ctx.dc,
                    x1,
                    y1 - ctx.scroll_y,
                    x2,
                    y2 - ctx.scroll_y,
                    ctx.palette.text_primary,
                );
            }
        }
        for run in &scene.runs {
            let (rx, ry) = sc.pt(run.x, run.y);
            let col = if run.small {
                ctx.palette.text_muted
            } else {
                ctx.palette.text_primary
            };
            draw_mermaid_text(
                ctx,
                rx,
                ry,
                &run.text,
                (box_left + sw - rx).max(8),
                false,
                col,
            );
        }
    }
    y + sh + pad6 * 2
}

/// If the active tab is a writable Markdown file and the Win32 clipboard holds a `CF_DIB`
/// image (without `CF_UNICODETEXT`), saves it to `<doc_dir>/assets/pasted-<ts>.png` and
/// inserts `![pasted image](assets/...)` at the caret. Returns `true` if handled.
pub(crate) fn try_paste_win32_clipboard_image(app: &mut AppState) -> bool {
    let is_md =
        app.tab().format == DocFormat::Markdown || is_markdown_path(app.tab().path.as_deref());
    if app.editor.is_null() || app.tab().read_only || !is_md {
        return false;
    }
    let has_text = unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 };
    let has_dib = unsafe { IsClipboardFormatAvailable(CF_DIB) != 0 };
    if has_text || !has_dib {
        return false;
    }
    let dib_bytes = match read_clipboard_dib(app.hwnd) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return false,
        Err(err) => {
            app.status_notice = Some(StatusNotice::warn(err));
            app.invalidate();
            return true;
        }
    };
    let img = match dib_to_rgba(&dib_bytes) {
        Ok(img) => img,
        Err(err) => {
            app.status_notice = Some(StatusNotice::warn(err));
            app.invalidate();
            return true;
        }
    };
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    match save_pasted_png(app.tab().path.as_deref(), &img, epoch) {
        Ok(snippet) => {
            let wide = to_wide(&snippet);
            unsafe {
                SendMessageW(app.editor, EM_REPLACESEL, 1, wide.as_ptr() as isize);
            }
            app.status_notice = Some(StatusNotice::info(snippet));
            app.invalidate();
        }
        Err(err) => {
            app.status_notice = Some(StatusNotice::warn(err));
            app.invalidate();
        }
    }
    true
}

fn read_clipboard_dib(
    owner: windows_sys::Win32::Foundation::HWND,
) -> Result<Option<Vec<u8>>, String> {
    unsafe {
        if OpenClipboard(owner) == 0 {
            return Ok(None);
        }
        let mut out: Result<Option<Vec<u8>>, String> = Ok(None);
        let handle = GetClipboardData(CF_DIB);
        if !handle.is_null() {
            let size = GlobalSize(handle);
            if size > MAX_DIB_BYTES {
                out = Err("Clipboard image exceeds 36 MiB DIB limit".to_owned());
            } else if size >= 40 {
                let ptr = GlobalLock(handle) as *const u8;
                if !ptr.is_null() {
                    let slice = std::slice::from_raw_parts(ptr, size);
                    out = Ok(Some(slice.to_vec()));
                    GlobalUnlock(handle);
                }
            }
        }
        CloseClipboard();
        out
    }
}
