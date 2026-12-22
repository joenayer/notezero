//! Win32 Reader View local bitmap rendering (`StretchDIBits`) and `CF_DIB` Markdown image paste
//! (#98 Slice 2). Zero hardcoded colors — every frame/caption color derives from `Palette`.

use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Graphics::Gdi::{
    SetStretchBltMode, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    HALFTONE, SRCCOPY,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::UI::Controls::EM_REPLACESEL;
use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

use notezero::core::design_tokens::scale_dp;
use notezero::core::md_live::is_markdown_path;
use notezero::core::reader_image::{
    dib_to_rgba, fit_image_box, load_local_image, save_pasted_png, DecodedImage,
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

/// Bounded linear cache of decoded Reader View bitmaps (zero `HashMap` per repo guardrail).
#[derive(Default)]
pub(crate) struct ReaderImageCache {
    doc_path: Option<String>,
    bg_color: u32,
    entries: Vec<(String, Option<CachedReaderBitmap>)>,
    total_bytes: usize,
}

impl ReaderImageCache {
    pub(crate) fn path_matches(&self, doc_path: Option<&str>) -> bool {
        self.entries.is_empty() || self.doc_path.as_deref() == doc_path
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
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == url) {
            return self.entries[pos].1.as_ref();
        }
        let loaded = load_local_image(doc_path, url)
            .ok()
            .map(|img| rgba_to_blended_bgra(&img, bg_color));
        let added_bytes = loaded.as_ref().map_or(0, |b| b.bgra.len());
        while (self.entries.len() >= MAX_CACHE_IMAGES
            || self.total_bytes.saturating_add(added_bytes) > MAX_CACHE_BYTES)
            && !self.entries.is_empty()
        {
            if let Some((_, Some(old))) = self.entries.first() {
                self.total_bytes = self.total_bytes.saturating_sub(old.bgra.len());
            }
            self.entries.remove(0);
        }
        self.total_bytes = self.total_bytes.saturating_add(added_bytes);
        self.entries.push((url.to_owned(), loaded));
        self.entries.last().and_then(|(_, v)| v.as_ref())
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
    if !ctx.dry_run {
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

/// If the active tab is a writable Markdown file and the Win32 clipboard holds a `CF_DIB`
/// image (without `CF_UNICODETEXT`), saves it to `<doc_dir>/assets/pasted-<ts>.png` and
/// inserts `![pasted image](assets/...)` at the caret. Returns `true` if handled.
pub(crate) fn try_paste_win32_clipboard_image(app: &mut AppState) -> bool {
    if app.editor.is_null() || app.tab().read_only || !is_markdown_path(app.tab().path.as_deref()) {
        return false;
    }
    let has_text = unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 };
    let has_dib = unsafe { IsClipboardFormatAvailable(CF_DIB) != 0 };
    if has_text || !has_dib {
        return false;
    }
    let Some(dib_bytes) = read_clipboard_dib(app.hwnd) else {
        return false;
    };
    let img = match dib_to_rgba(&dib_bytes) {
        Ok(img) => img,
        Err(err) => {
            app.status_notice = Some(StatusNotice::warn(format!("Image paste failed: {err}")));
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
            app.status_notice = Some(StatusNotice::info(format!("Saved pasted image: {snippet}")));
            app.invalidate();
        }
        Err(err) => {
            app.status_notice = Some(StatusNotice::warn(err));
            app.invalidate();
        }
    }
    true
}

fn read_clipboard_dib(owner: windows_sys::Win32::Foundation::HWND) -> Option<Vec<u8>> {
    unsafe {
        if OpenClipboard(owner) == 0 {
            return None;
        }
        let mut out = None;
        let handle = GetClipboardData(CF_DIB);
        if !handle.is_null() {
            let size = GlobalSize(handle);
            if (40..=notezero::core::reader_image::MAX_IMAGE_FILE_BYTES).contains(&size) {
                let ptr = GlobalLock(handle) as *const u8;
                if !ptr.is_null() {
                    let slice = std::slice::from_raw_parts(ptr, size);
                    out = Some(slice.to_vec());
                    GlobalUnlock(handle);
                }
            }
        }
        CloseClipboard();
        out
    }
}
