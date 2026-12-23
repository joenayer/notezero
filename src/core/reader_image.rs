//! Local Markdown image extraction, safe relative-path resolution, scaling, and clipboard paste (#98 Slice 2).

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub use crate::core::image_codec::{
    decode_image_bytes, dib_to_rgba, encode_png_rgba, DecodedImage, MAX_DIB_BYTES, MAX_IMAGE_DIM,
    MAX_IMAGE_FILE_BYTES, MAX_IMAGE_PIXELS, MAX_PASTE_PIXELS,
};
use crate::core::reader::DocSpan;

/// Returns `(alt, url)` when a Markdown paragraph consists solely of a single `![alt](url)` image.
pub fn extract_standalone_image(spans: &[DocSpan]) -> Option<(&str, &str)> {
    let mut found: Option<(&str, &str)> = None;
    for sp in spans {
        if sp.style.is_image {
            if found.is_some() {
                return None;
            }
            let url = sp.style.link.as_deref()?;
            let alt = sp
                .text
                .strip_prefix("[img: ")
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or("");
            found = Some((alt, url));
        } else if !sp.text.trim().is_empty() {
            return None;
        }
    }
    found
}

/// Resolves a Markdown image path strictly relative to `doc_path`'s directory.
/// Rejects remote URLs, NUL/control chars, absolute/UNC paths, and `..` / symlink escapes.
pub fn resolve_local_image_path(doc_path: Option<&str>, img_url: &str) -> Option<PathBuf> {
    let doc_dir = Path::new(doc_path?).parent()?;
    let trimmed = img_url.trim().trim_start_matches('<').trim_end_matches('>');
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let decoded = decode_percent_spaces(without_query);
    if decoded.is_empty() || decoded.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    let lower = decoded.to_ascii_lowercase();
    const SCHEMES: &[&str] = &[
        "http://",
        "https://",
        "data:",
        "javascript:",
        "file:",
        "mailto:",
        "ftp:",
    ];
    if SCHEMES.iter().any(|p| lower.starts_with(p))
        || decoded.starts_with("//")
        || decoded.starts_with(r"\\")
        || decoded.contains('\\')
    {
        return None;
    }
    let rel = Path::new(&decoded);
    if rel.is_absolute() {
        return None;
    }
    for comp in rel.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    let candidate = doc_dir.join(rel);
    let canon_dir = fs::canonicalize(doc_dir).ok()?;
    let canon_img = fs::canonicalize(&candidate).ok()?;
    if !canon_img.starts_with(&canon_dir) || !canon_img.is_file() {
        return None;
    }
    Some(canon_img)
}

fn decode_percent_spaces(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                let b = (hi << 4) | lo;
                if b >= 0x20 && b != 0x7F {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Loads and decodes a local PNG or BMP image referenced by `img_url` relative to `doc_path`.
pub fn load_local_image(doc_path: Option<&str>, img_url: &str) -> Result<DecodedImage, String> {
    let bytes = load_local_image_bytes(doc_path, img_url).map_err(str::to_owned)?;
    decode_image_bytes(&bytes)
}

fn load_local_image_bytes(doc_path: Option<&str>, img_url: &str) -> Result<Vec<u8>, &'static str> {
    let path =
        resolve_local_image_path(doc_path, img_url).ok_or("Image path is not a safe local file")?;
    let meta = fs::metadata(&path).map_err(|_| "Image metadata error")?;
    if meta.len() as usize > MAX_IMAGE_FILE_BYTES {
        return Err("Image exceeds 16 MiB limit");
    }
    fs::read(&path).map_err(|_| "Image read error")
}

/// Computes aspect-ratio-preserving display dimensions without upscaling small images.
pub fn fit_image_box(img_w: u32, img_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if img_w == 0 || img_h == 0 || max_w == 0 || max_h == 0 {
        return (0, 0);
    }
    let mut w = img_w as u64;
    let mut h = img_h as u64;
    if w > max_w as u64 {
        h = (h * max_w as u64) / w;
        w = max_w as u64;
    }
    if h > max_h as u64 && h > 0 {
        w = (w * max_h as u64) / h;
        h = max_h as u64;
    }
    (w.max(1) as u32, h.max(1) as u32)
}

/// Downscales an RGBA image to fit within `(max_w, max_h)` using nearest-neighbor sampling.
pub fn downscale_rgba(img: &DecodedImage, max_w: u32, max_h: u32) -> DecodedImage {
    let (tw, th) = fit_image_box(img.width, img.height, max_w, max_h);
    if tw == 0 || th == 0 || (tw == img.width && th == img.height) {
        return img.clone();
    }
    let mut rgba = vec![0u8; (tw as usize) * (th as usize) * 4];
    for y in 0..th as usize {
        let sy = (y * img.height as usize) / th as usize;
        for x in 0..tw as usize {
            let sx = (x * img.width as usize) / tw as usize;
            let s = (sy * img.width as usize + sx) * 4;
            let d = (y * tw as usize + x) * 4;
            if s + 4 <= img.rgba.len() {
                rgba[d..d + 4].copy_from_slice(&img.rgba[s..s + 4]);
            }
        }
    }
    DecodedImage {
        width: tw,
        height: th,
        rgba,
    }
}

/// Saves a pasted RGBA image as a PNG under `<doc_dir>/assets/pasted-<epoch_secs>.png`
/// and returns the Markdown image snippet `![pasted image](assets/...)`.
/// Automatically downscales images above `MAX_PASTE_PIXELS` so stored-block PNGs always
/// fit under `MAX_IMAGE_FILE_BYTES` (16 MiB) and reload cleanly in Reader View.
pub fn save_pasted_png(
    doc_path: Option<&str>,
    img: &DecodedImage,
    epoch_secs: u64,
) -> Result<String, String> {
    let doc_dir = Path::new(
        doc_path.ok_or_else(|| "Save the Markdown file first before pasting images".to_owned())?,
    )
    .parent()
    .ok_or_else(|| "Invalid document directory".to_owned())?;
    let assets_dir = doc_dir.join("assets");
    fs::create_dir_all(&assets_dir).map_err(|_| "Failed to create assets dir".to_owned())?;

    let pixels = (img.width as usize).saturating_mul(img.height as usize);
    let scaled_storage;
    let to_encode = if pixels > MAX_PASTE_PIXELS && img.width > 0 && img.height > 0 {
        let scale = (MAX_PASTE_PIXELS as f64 / pixels as f64).sqrt();
        let tw = ((img.width as f64 * scale).floor() as u32).max(1);
        let th = ((img.height as f64 * scale).floor() as u32).max(1);
        scaled_storage = downscale_rgba(img, tw, th);
        &scaled_storage
    } else {
        img
    };
    let png = encode_png_rgba(to_encode.width, to_encode.height, &to_encode.rgba)?;

    let pid = std::process::id();
    for suffix in 0u32..1000 {
        let filename = if suffix == 0 {
            format!("pasted-{epoch_secs}.png")
        } else {
            format!("pasted-{epoch_secs}-{suffix}.png")
        };
        let target = assets_dir.join(&filename);
        if target.exists() {
            continue;
        }
        let tmp = assets_dir.join(format!(".pasted-{epoch_secs}-{pid}-{suffix}.tmp"));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("Failed to create temp image".to_owned()),
        };
        if file.write_all(&png).and_then(|()| file.sync_all()).is_err() {
            drop(file);
            let _ = fs::remove_file(&tmp);
            return Err("Failed to write temp image".to_owned());
        }
        drop(file);
        if fs::rename(&tmp, &target).is_err() {
            let _ = fs::remove_file(&tmp);
            return Err("Failed to finalize pasted image".to_owned());
        }
        return Ok(format!("![pasted image](assets/{filename})"));
    }
    Err("Too many pasted images created in the same second".to_owned())
}
