//! Linux GTK 3 Reader View inline local bitmap rendering via `gdk_pixbuf_new_from_data`
//! and `gtk_text_buffer_insert_pixbuf` (#98 Slice 2). Falls back cleanly to `[img: alt]`.

use std::ffi::{c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use notezero::core::design_tokens::SemanticPalette;
use notezero::core::mermaid_raster::render_math_rgba;
use notezero::core::mermaid_svg::{render_mermaid_rgba, MermaidScene};
use notezero::core::reader_image::{
    downscale_rgba, load_local_image, resolve_local_image_path, DecodedImage,
};
use notezero::core::reader_math_visual::MathScene;
use notezero::core::settings::ThemeMode;

use crate::linux::gtk_ffi::{
    cstr, sanitize_for_gtk_utf8, GPointer, GtkLib, GtkTextBuffer, GtkTextIter,
};
use crate::linux::reader_tags::{LinuxHeadingAnchor, LinuxReaderHit, StyledReaderOutput};

type GdkPixbufNewFromDataFn = unsafe extern "C" fn(
    *const u8,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    Option<unsafe extern "C" fn(*mut u8, GPointer)>,
    GPointer,
) -> GPointer;
type GObjectUnrefFn = unsafe extern "C" fn(GPointer);

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;
const MAX_GTK_IMG_W: u32 = 720;
const MAX_GTK_IMG_H: u32 = 480;
const MAX_GTK_CACHE_ENTRIES: usize = 16;

type CachedGtkImg = (PathBuf, (u64, u64), DecodedImage);
static PIXBUF_FNS: OnceLock<Option<(GdkPixbufNewFromDataFn, GObjectUnrefFn)>> = OnceLock::new();
static GTK_IMG_CACHE: OnceLock<Mutex<Vec<CachedGtkImg>>> = OnceLock::new();

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

unsafe extern "C" fn destroy_rgba_box(pixels: *mut u8, data: GPointer) {
    if !pixels.is_null() {
        let len = data as usize;
        let slice = std::ptr::slice_from_raw_parts_mut(pixels, len);
        drop(Box::from_raw(slice));
    }
}

unsafe fn load_pixbuf_fns() -> Option<(GdkPixbufNewFromDataFn, GObjectUnrefFn)> {
    *PIXBUF_FNS.get_or_init(|| {
        let pb_lib = dlopen(c"libgdk_pixbuf-2.0.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL);
        if pb_lib.is_null() {
            return None;
        }
        let sym = dlsym(pb_lib, c"gdk_pixbuf_new_from_data".as_ptr());
        if sym.is_null() {
            return None;
        }
        let go_lib = dlopen(c"libgobject-2.0.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL);
        let unref_sym = if !go_lib.is_null() {
            dlsym(go_lib, c"g_object_unref".as_ptr())
        } else {
            dlsym(pb_lib, c"g_object_unref".as_ptr())
        };
        if unref_sym.is_null() {
            return None;
        }
        Some((
            std::mem::transmute::<*mut c_void, GdkPixbufNewFromDataFn>(sym),
            std::mem::transmute::<*mut c_void, GObjectUnrefFn>(unref_sym),
        ))
    })
}

fn load_cached_scaled_image(doc_path: Option<&str>, url: &str) -> Option<DecodedImage> {
    let path = resolve_local_image_path(doc_path, url)?;
    let meta = std::fs::metadata(&path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| {
            d.as_secs() ^ (d.subsec_nanos() as u64).rotate_left(32)
        });
    let stamp = (mtime, meta.len());
    let cache = GTK_IMG_CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = cache.lock() {
        if let Some(pos) = guard.iter().position(|(p, _, _)| p == &path) {
            if guard[pos].1 == stamp {
                let item = guard.remove(pos);
                let cloned = item.2.clone();
                guard.push(item);
                return Some(cloned);
            }
            guard.remove(pos);
        }
    }
    let img = load_local_image(doc_path, url).ok()?;
    let scaled = downscale_rgba(&img, MAX_GTK_IMG_W, MAX_GTK_IMG_H);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_GTK_CACHE_ENTRIES {
            guard.remove(0);
        }
        guard.push((path, stamp, scaled.clone()));
    }
    Some(scaled)
}

unsafe fn insert_rgba_pixbuf(
    gtk: &GtkLib,
    rdr_buf: GtkTextBuffer,
    img: DecodedImage,
    alt: &str,
) -> bool {
    let Some(insert_pb) = gtk.gtk_text_buffer_insert_pixbuf else {
        return false;
    };
    let Some((new_from_data, unref)) = load_pixbuf_fns() else {
        return false;
    };
    let expected = (img.width as usize)
        .saturating_mul(img.height as usize)
        .saturating_mul(4);
    if img.width == 0 || img.height == 0 || img.rgba.len() != expected {
        return false;
    }
    let len = img.rgba.len();
    let boxed: Box<[u8]> = img.rgba.into_boxed_slice();
    let raw_ptr = Box::into_raw(boxed) as *mut u8;
    let pb = new_from_data(
        raw_ptr,
        0, // GDK_COLORSPACE_RGB
        1, // has_alpha = TRUE
        8,
        img.width as c_int,
        img.height as c_int,
        (img.width * 4) as c_int,
        Some(destroy_rgba_box),
        len as GPointer,
    );
    if pb.is_null() {
        destroy_rgba_box(raw_ptr, len as GPointer);
        return false;
    }
    let mut end = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut end);
    insert_pb(rdr_buf, &mut end, pb);
    unref(pb);
    if !alt.is_empty() {
        let cap = format!("\n{alt}");
        let (clean, _) = sanitize_for_gtk_utf8(&cap);
        let start_off = (gtk.gtk_text_buffer_get_char_count)(rdr_buf);
        (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut end);
        (gtk.gtk_text_buffer_insert)(
            rdr_buf,
            &mut end,
            clean.as_ptr().cast(),
            clean.len() as c_int,
        );
        let mut s_it = GtkTextIter::zeroed();
        let mut e_it = GtkTextIter::zeroed();
        (gtk.gtk_text_buffer_get_iter_at_offset)(rdr_buf, &mut s_it, start_off);
        (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut e_it);
        let tag = cstr("quote");
        (gtk.gtk_text_buffer_apply_tag_by_name)(rdr_buf, tag.as_ptr(), &s_it, &e_it);
    }
    true
}

unsafe fn try_insert_pixbuf_image(
    gtk: &GtkLib,
    rdr_buf: GtkTextBuffer,
    doc_path: Option<&str>,
    url: &str,
    alt: &str,
) -> bool {
    let Some(scaled) = load_cached_scaled_image(doc_path, url) else {
        return false;
    };
    insert_rgba_pixbuf(gtk, rdr_buf, scaled, alt)
}

unsafe fn try_insert_math_pixbuf(
    gtk: &GtkLib,
    rdr_buf: GtkTextBuffer,
    scene: &MathScene,
    theme: ThemeMode,
) -> bool {
    let palette = match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    };
    let img = render_math_rgba(scene, &palette);
    if !insert_rgba_pixbuf(gtk, rdr_buf, img, "") {
        return false;
    }
    let mut end = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut end);
    (gtk.gtk_text_buffer_insert)(rdr_buf, &mut end, cstr("\n\n").as_ptr(), 2);
    true
}

unsafe fn try_insert_mermaid_pixbuf(
    gtk: &GtkLib,
    rdr_buf: GtkTextBuffer,
    scene: &MermaidScene,
    theme: ThemeMode,
) -> bool {
    let palette = match theme {
        ThemeMode::Dark => SemanticPalette::dark_mica(),
        ThemeMode::Paper => SemanticPalette::warm_paper(),
        ThemeMode::Light | ThemeMode::System => SemanticPalette::light_mica(),
    };
    let img = render_mermaid_rgba(scene, &palette);
    if !insert_rgba_pixbuf(gtk, rdr_buf, img, "") {
        return false;
    }
    let mut end = GtkTextIter::zeroed();
    (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut end);
    (gtk.gtk_text_buffer_insert)(rdr_buf, &mut end, cstr("\n\n").as_ptr(), 2);
    true
}

/// Inserts styled segments into `rdr_buf`, substituting standalone local images and Mermaid
/// diagrams with `GdkPixbuf` bitmaps and adjusting subsequent `hits` and `headings` char offsets cleanly.
pub(crate) unsafe fn insert_styled_segments_with_images(
    gtk: &GtkLib,
    rdr_buf: GtkTextBuffer,
    mut styled: StyledReaderOutput,
    doc_path: Option<&str>,
    theme: ThemeMode,
) -> (Vec<LinuxReaderHit>, Vec<LinuxHeadingAnchor>) {
    let mut planned_pos: isize = 0;
    let mut shift: isize = 0;
    for (seg_idx, (text, tags)) in styled.segments.into_iter().enumerate() {
        if text.is_empty() {
            continue;
        }
        let planned_chars = text.chars().count() as isize;
        let img_match = styled
            .images
            .iter()
            .find(|(idx, _, _)| *idx == seg_idx)
            .cloned();
        let mermaid_match = styled
            .mermaids
            .iter()
            .find(|(idx, _)| *idx == seg_idx)
            .cloned();
        let math_match = styled
            .maths
            .iter()
            .find(|(idx, _)| *idx == seg_idx)
            .cloned();
        let before = (gtk.gtk_text_buffer_get_char_count)(rdr_buf) as isize;
        let inserted_img = if let Some((_, alt, url)) = img_match {
            try_insert_pixbuf_image(gtk, rdr_buf, doc_path, &url, &alt)
        } else if let Some((_, scene)) = mermaid_match {
            try_insert_mermaid_pixbuf(gtk, rdr_buf, &scene, theme)
        } else if let Some((_, scene)) = math_match {
            try_insert_math_pixbuf(gtk, rdr_buf, &scene, theme)
        } else {
            false
        };
        if !inserted_img {
            let (clean, _) = sanitize_for_gtk_utf8(&text);
            let start_off = before as c_int;
            let mut end = GtkTextIter::zeroed();
            (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut end);
            (gtk.gtk_text_buffer_insert)(
                rdr_buf,
                &mut end,
                clean.as_ptr().cast(),
                clean.len() as c_int,
            );
            if !tags.is_empty() {
                let mut s_it = GtkTextIter::zeroed();
                let mut e_it = GtkTextIter::zeroed();
                (gtk.gtk_text_buffer_get_iter_at_offset)(rdr_buf, &mut s_it, start_off);
                (gtk.gtk_text_buffer_get_end_iter)(rdr_buf, &mut e_it);
                for tag in tags {
                    let t = cstr(tag);
                    (gtk.gtk_text_buffer_apply_tag_by_name)(rdr_buf, t.as_ptr(), &s_it, &e_it);
                }
            }
        }
        let after = (gtk.gtk_text_buffer_get_char_count)(rdr_buf) as isize;
        let delta = (after - before) - planned_chars;
        if delta != 0 {
            let threshold = (planned_pos + shift).max(0) as usize;
            adjust_offsets(&mut styled.hits, &mut styled.headings, threshold, delta);
            shift += delta;
        }
        planned_pos += planned_chars;
    }
    (styled.hits, styled.headings)
}

/// Pure-Rust offset adjuster when an inline pixbuf replaces a placeholder text segment.
pub(crate) fn adjust_offsets(
    hits: &mut [LinuxReaderHit],
    headings: &mut [LinuxHeadingAnchor],
    threshold: usize,
    delta: isize,
) {
    let shift_val = |v: usize| -> usize {
        if v > threshold {
            (v as isize + delta).max(0) as usize
        } else {
            v
        }
    };
    for h in hits {
        h.start_char = shift_val(h.start_char);
        h.end_char = shift_val(h.end_char);
    }
    for hd in headings {
        hd.rdr_char_offset = shift_val(hd.rdr_char_offset);
    }
}
