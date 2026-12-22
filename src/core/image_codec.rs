//! Pure-Rust, zero-`unsafe` PNG + BMP decoder, Win32 `CF_DIB` converter, and PNG encoder (#98 Slice 2).

use crate::core::cab_inflate::inflate_raw_into;

pub const MAX_IMAGE_FILE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_DIB_BYTES: usize = 36 * 1024 * 1024;
pub const MAX_IMAGE_DIM: u32 = 4096;
pub const MAX_IMAGE_PIXELS: usize = 8_000_000;
/// Cap for uncompressed stored-block PNG encoding so saved PNGs always stay under 16 MiB.
pub const MAX_PASTE_PIXELS: usize = 3_500_000;
const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// Decoded RGBA8 bitmap (`width * height * 4` bytes, top-to-bottom).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes PNG or BMP bytes into an RGBA8 `DecodedImage`.
pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, String> {
    decode_image_inner(bytes).map_err(str::to_owned)
}

fn decode_image_inner(bytes: &[u8]) -> Result<DecodedImage, &'static str> {
    if bytes.len() > MAX_IMAGE_FILE_BYTES {
        return Err("Image exceeds 16 MiB limit");
    }
    if bytes.len() >= 8 && bytes[..8] == PNG_SIG {
        decode_png(bytes)
    } else if bytes.len() >= 2 && &bytes[..2] == b"BM" {
        decode_bmp(bytes)
    } else {
        Err("Unsupported image format (expected PNG or BMP)")
    }
}

fn validate_dims(w: u32, h: u32) -> Result<usize, &'static str> {
    if w == 0 || h == 0 || w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return Err("Image dimensions out of bounds");
    }
    let pixels = (w as usize)
        .checked_mul(h as usize)
        .ok_or("Image size overflow")?;
    if pixels > MAX_IMAGE_PIXELS {
        return Err("Image pixel count exceeds 8M limit");
    }
    Ok(pixels)
}

fn be_u32(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)?.try_into().ok().map(u32::from_be_bytes)
}
fn le_u16(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o + 2)?.try_into().ok().map(u16::from_le_bytes)
}
fn le_u32(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)?.try_into().ok().map(u32::from_le_bytes)
}
fn le_i32(b: &[u8], o: usize) -> Option<i32> {
    b.get(o..o + 4)?.try_into().ok().map(i32::from_le_bytes)
}

fn decode_png(bytes: &[u8]) -> Result<DecodedImage, &'static str> {
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 0u8;
    let mut color_type = 0u8;
    let mut got_ihdr = false;
    let mut got_plte = false;
    let mut got_trns = false;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();

    while pos + 12 <= bytes.len() {
        let len = be_u32(bytes, pos).ok_or("Truncated PNG chunk length")? as usize;
        let ctype = bytes
            .get(pos + 4..pos + 8)
            .ok_or("Truncated PNG chunk type")?;
        let data_start = pos + 8;
        let data_end = data_start.checked_add(len).ok_or("PNG chunk overflow")?;
        let next_pos = data_end.checked_add(4).ok_or("PNG CRC overflow")?;
        let data = bytes
            .get(data_start..data_end)
            .ok_or("Truncated PNG chunk data")?;
        let expected_crc = be_u32(bytes, data_end).ok_or("Truncated PNG CRC")?;
        if crc32_ieee(&bytes[pos + 4..data_end]) != expected_crc {
            return Err("Corrupt PNG chunk CRC-32");
        }
        if !got_ihdr && ctype != b"IHDR" {
            return Err("PNG IHDR must be first chunk");
        }
        match ctype {
            b"IHDR" => {
                if got_ihdr || len != 13 {
                    return Err("Invalid or duplicate PNG IHDR");
                }
                width = be_u32(data, 0).ok_or("Bad IHDR width")?;
                height = be_u32(data, 4).ok_or("Bad IHDR height")?;
                bit_depth = data[8];
                color_type = data[9];
                if data[10] != 0 || data[11] != 0 || data[12] != 0 {
                    return Err("Unsupported PNG compression/filter/interlace");
                }
                let _ = validate_dims(width, height)?;
                let depth_ok = match color_type {
                    0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
                    3 => matches!(bit_depth, 1 | 2 | 4 | 8),
                    2 | 4 | 6 => matches!(bit_depth, 8 | 16),
                    _ => false,
                };
                if !depth_ok {
                    return Err("Unsupported PNG color type or bit depth");
                }
                got_ihdr = true;
            }
            b"PLTE" => {
                if got_plte || (len / 3) * 3 != len || len == 0 || len > 768 {
                    return Err("Invalid or duplicate PNG PLTE chunk");
                }
                got_plte = true;
                let mut k = 0usize;
                while k + 3 <= data.len() {
                    palette.push([data[k], data[k + 1], data[k + 2]]);
                    k += 3;
                }
            }
            b"tRNS" => {
                if got_trns {
                    return Err("Duplicate PNG tRNS chunk");
                }
                got_trns = true;
                trns.extend_from_slice(data);
            }
            b"IDAT" => {
                if idat.len().saturating_add(len) > MAX_IMAGE_FILE_BYTES {
                    return Err("PNG IDAT exceeds size limit");
                }
                idat.extend_from_slice(data);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = next_pos;
    }

    if !got_ihdr || idat.len() < 6 {
        return Err("Missing PNG IHDR or IDAT");
    }
    let cmf = idat[0];
    let flg = idat[1];
    let zhdr = ((cmf as u16) << 8) | (flg as u16);
    if (cmf & 0x0F) != 8 || (zhdr / 31) * 31 != zhdr || (flg & 0x20) != 0 {
        return Err("Invalid PNG zlib header");
    }

    let channels: usize = match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err("Unsupported PNG color type"),
    };
    let bpp = (channels * bit_depth as usize).div_ceil(8);
    let stride = (width as usize)
        .checked_mul(channels * bit_depth as usize)
        .ok_or("PNG stride overflow")?
        .div_ceil(8);
    let expected_raw = (height as usize)
        .checked_mul(stride + 1)
        .ok_or("PNG raw buffer overflow")?;
    let mut raw = Vec::new();
    inflate_raw_into(&idat[2..idat.len() - 4], &mut raw, expected_raw)
        .map_err(|_| "PNG inflate failed")?;
    if raw.len() < expected_raw {
        return Err("Truncated PNG inflated scanlines");
    }
    let expected_adler = be_u32(&idat, idat.len() - 4).ok_or("Missing PNG zlib Adler-32")?;
    if adler32(&raw) != expected_adler {
        return Err("Corrupt PNG zlib Adler-32 checksum");
    }

    let mut prev = vec![0u8; stride];
    let mut cur = vec![0u8; stride];
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for row in 0..height as usize {
        let base = row * (stride + 1);
        let filter = raw[base];
        let src = &raw[base + 1..base + 1 + stride];
        unfilter_png_row(filter, src, &prev, &mut cur, bpp)?;
        expand_png_row(
            &cur,
            width as usize,
            color_type,
            bit_depth,
            &palette,
            &trns,
            &mut rgba,
        )?;
        prev.copy_from_slice(&cur);
    }
    Ok(DecodedImage {
        width,
        height,
        rgba,
    })
}

fn unfilter_png_row(
    filter: u8,
    src: &[u8],
    prev: &[u8],
    cur: &mut [u8],
    bpp: usize,
) -> Result<(), &'static str> {
    match filter {
        0 => cur.copy_from_slice(src),
        1 => {
            for i in 0..src.len() {
                let left = if i >= bpp { cur[i - bpp] } else { 0 };
                cur[i] = src[i].wrapping_add(left);
            }
        }
        2 => {
            for i in 0..src.len() {
                cur[i] = src[i].wrapping_add(prev[i]);
            }
        }
        3 => {
            for i in 0..src.len() {
                let left = if i >= bpp { cur[i - bpp] as u16 } else { 0 };
                let up = prev[i] as u16;
                cur[i] = src[i].wrapping_add(((left + up) / 2) as u8);
            }
        }
        4 => {
            for i in 0..src.len() {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let b = prev[i];
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                cur[i] = src[i].wrapping_add(paeth(a, b, c));
            }
        }
        _ => return Err("Unknown PNG scanline filter"),
    }
    Ok(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ai, bi, ci) = (a as i32, b as i32, c as i32);
    let p = ai + bi - ci;
    let pa = (p - ai).abs();
    let pb = (p - bi).abs();
    let pc = (p - ci).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn expand_png_row(
    cur: &[u8],
    width: usize,
    color_type: u8,
    bit_depth: u8,
    palette: &[[u8; 3]],
    trns: &[u8],
    out: &mut Vec<u8>,
) -> Result<(), &'static str> {
    let step = if bit_depth == 16 { 2 } else { 1 };
    if bit_depth < 8 {
        let mask = (1u8 << bit_depth) - 1;
        let max_v = mask as u16;
        let trns_gray = (trns.len() >= 2).then(|| u16::from_be_bytes([trns[0], trns[1]]));
        for x in 0..width {
            let bit_off = x * bit_depth as usize;
            let shift = 8 - bit_depth as usize - (bit_off & 7);
            let sample = (cur[bit_off / 8] >> shift) & mask;
            if color_type == 3 {
                let rgb = palette
                    .get(sample as usize)
                    .ok_or("PNG palette index out of range")?;
                let a = trns.get(sample as usize).copied().unwrap_or(255);
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
            } else {
                let v = ((sample as u16 * 255) / max_v) as u8;
                let a = if trns_gray == Some(sample as u16) {
                    0
                } else {
                    255
                };
                out.extend_from_slice(&[v, v, v, a]);
            }
        }
        return Ok(());
    }
    match color_type {
        0 => {
            let trns_gray = (trns.len() >= 2).then(|| u16::from_be_bytes([trns[0], trns[1]]));
            for ch in cur.chunks_exact(step) {
                let sample = if step == 2 {
                    u16::from_be_bytes([ch[0], ch[1]])
                } else {
                    ch[0] as u16
                };
                let a = if trns_gray == Some(sample) { 0 } else { 255 };
                out.extend_from_slice(&[ch[0], ch[0], ch[0], a]);
            }
        }
        2 => {
            let trns_rgb = (trns.len() >= 6).then(|| {
                (
                    u16::from_be_bytes([trns[0], trns[1]]),
                    u16::from_be_bytes([trns[2], trns[3]]),
                    u16::from_be_bytes([trns[4], trns[5]]),
                )
            });
            for px in cur.chunks_exact(3 * step) {
                let sample = if step == 2 {
                    (
                        u16::from_be_bytes([px[0], px[1]]),
                        u16::from_be_bytes([px[2], px[3]]),
                        u16::from_be_bytes([px[4], px[5]]),
                    )
                } else {
                    (px[0] as u16, px[1] as u16, px[2] as u16)
                };
                let a = if trns_rgb == Some(sample) { 0 } else { 255 };
                out.extend_from_slice(&[px[0], px[step], px[2 * step], a]);
            }
        }
        3 => {
            for &idx in cur {
                let rgb = palette
                    .get(idx as usize)
                    .ok_or("PNG palette index out of range")?;
                let a = trns.get(idx as usize).copied().unwrap_or(255);
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
            }
        }
        4 => {
            for px in cur.chunks_exact(2 * step) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[step]]);
            }
        }
        6 => {
            for px in cur.chunks_exact(4 * step) {
                out.extend_from_slice(&[px[0], px[step], px[2 * step], px[3 * step]]);
            }
        }
        _ => return Err("Unsupported PNG color type"),
    }
    Ok(())
}

fn decode_bmp(bytes: &[u8]) -> Result<DecodedImage, &'static str> {
    if bytes.len() < 54 {
        return Err("Truncated BMP header");
    }
    let pixel_offset = le_u32(bytes, 10).ok_or("Bad BMP offset")? as usize;
    let dib_size = le_u32(bytes, 14).ok_or("Bad BMP DIB size")? as usize;
    if dib_size < 40 || pixel_offset < 14 + dib_size || pixel_offset >= bytes.len() {
        return Err("Unsupported BMP header layout");
    }
    decode_dib_with_pixels(&bytes[14..], &bytes[pixel_offset..])
}

/// Converts a Windows `CF_DIB` (`BITMAPINFOHEADER` + pixels) clipboard buffer into RGBA8.
pub fn dib_to_rgba(dib: &[u8]) -> Result<DecodedImage, String> {
    dib_to_rgba_inner(dib).map_err(str::to_owned)
}

fn dib_to_rgba_inner(dib: &[u8]) -> Result<DecodedImage, &'static str> {
    if dib.len() < 40 {
        return Err("Truncated CF_DIB header");
    }
    let dib_size = le_u32(dib, 0).ok_or("Bad DIB size")? as usize;
    if dib_size < 40 || dib_size >= dib.len() {
        return Err("Invalid CF_DIB header size");
    }
    let compression = le_u32(dib, 16).ok_or("Bad DIB compression")?;
    let extra_masks = if compression == 3 && dib_size == 40 {
        12
    } else {
        0
    };
    let px_start = dib_size.saturating_add(extra_masks);
    if px_start >= dib.len() {
        return Err("Truncated CF_DIB pixel data");
    }
    decode_dib_with_pixels(dib, &dib[px_start..])
}

fn decode_dib_with_pixels(dib: &[u8], pixels: &[u8]) -> Result<DecodedImage, &'static str> {
    let dib_size = le_u32(dib, 0).ok_or("Bad DIB size")? as usize;
    let w_raw = le_i32(dib, 4).ok_or("Bad DIB width")?;
    let h_raw = le_i32(dib, 8).ok_or("Bad DIB height")?;
    let bpp = le_u16(dib, 14).ok_or("Bad DIB bpp")?;
    let compression = le_u32(dib, 16).ok_or("Bad DIB compression")?;
    if w_raw <= 0 || h_raw == 0 || h_raw == i32::MIN {
        return Err("Invalid DIB dimensions");
    }
    if !matches!(bpp, 24 | 32) || !matches!(compression, 0 | 3) || (compression == 3 && bpp != 32) {
        return Err("Unsupported DIB bit depth or compression");
    }
    let masks = if compression == 3 {
        let r = le_u32(dib, 40).ok_or("Missing BI_BITFIELDS R mask")?;
        let g = le_u32(dib, 44).ok_or("Missing BI_BITFIELDS G mask")?;
        let b = le_u32(dib, 48).ok_or("Missing BI_BITFIELDS B mask")?;
        let a = if dib_size >= 56 {
            le_u32(dib, 52).unwrap_or(0)
        } else {
            0
        };
        if r == 0 || g == 0 || b == 0 || (r & g) != 0 || (r & b) != 0 || (g & b) != 0 {
            return Err("Invalid BI_BITFIELDS channel masks");
        }
        Some((r, g, b, a))
    } else {
        None
    };
    let width = w_raw as u32;
    let top_down = h_raw < 0;
    let height = h_raw.unsigned_abs();
    let _ = validate_dims(width, height)?;

    let bytes_per_px = (bpp / 8) as usize;
    let row_stride = ((width as usize * bytes_per_px) + 3) & !3;
    let needed = row_stride
        .checked_mul(height as usize)
        .ok_or("DIB stride overflow")?;
    if pixels.len() < needed {
        return Err("Truncated DIB pixel buffer");
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    let mut any_alpha = false;
    for y in 0..height as usize {
        let src_row = if top_down { y } else { height as usize - 1 - y };
        let src_base = src_row * row_stride;
        let dst_base = y * (width as usize) * 4;
        for x in 0..width as usize {
            let s = src_base + x * bytes_per_px;
            let d = dst_base + x * 4;
            if let Some((rm, gm, bm, am)) = masks {
                let px =
                    u32::from_le_bytes([pixels[s], pixels[s + 1], pixels[s + 2], pixels[s + 3]]);
                rgba[d] = extract_mask_channel(px, rm);
                rgba[d + 1] = extract_mask_channel(px, gm);
                rgba[d + 2] = extract_mask_channel(px, bm);
                let a = if am != 0 {
                    extract_mask_channel(px, am)
                } else {
                    255
                };
                if am != 0 && a != 0 {
                    any_alpha = true;
                }
                rgba[d + 3] = a;
            } else {
                rgba[d] = pixels[s + 2];
                rgba[d + 1] = pixels[s + 1];
                rgba[d + 2] = pixels[s];
                let a = if bytes_per_px == 4 {
                    pixels[s + 3]
                } else {
                    255
                };
                if bytes_per_px == 4 && a != 0 {
                    any_alpha = true;
                }
                rgba[d + 3] = a;
            }
        }
    }
    let has_alpha_channel = bytes_per_px == 4 && masks.is_none_or(|(_, _, _, am)| am != 0);
    if has_alpha_channel && !any_alpha {
        let mut idx = 3usize;
        while idx < rgba.len() {
            rgba[idx] = 255;
            idx += 4;
        }
    }
    Ok(DecodedImage {
        width,
        height,
        rgba,
    })
}

fn extract_mask_channel(px: u32, mask: u32) -> u8 {
    let shift = mask.trailing_zeros();
    let max_v = mask >> shift;
    if max_v == 0 {
        return 0;
    }
    let val = (px & mask) >> shift;
    ((val as u64 * 255) / max_v as u64) as u8
}

/// Encodes an RGBA8 image into a valid PNG (RFC 1950 zlib stored blocks, zero external crates).
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let pixels = validate_dims(width, height).map_err(str::to_owned)?;
    if rgba.len() != pixels * 4 {
        return Err("RGBA buffer length mismatch".to_owned());
    }
    let row_bytes = (width as usize) * 4;
    let raw_len = (height as usize) * (row_bytes + 1);
    let mut raw = Vec::with_capacity(raw_len);
    for y in 0..height as usize {
        raw.push(0); // filter = None
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Wrap raw scanlines in valid zlib stored blocks (max 65535 bytes per block).
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut off = 0usize;
    while off < raw.len() || raw.is_empty() {
        let end = (off + 65535).min(raw.len());
        let is_last = end == raw.len();
        let block = &raw[off..end];
        let blen = block.len() as u16;
        zlib.push(u8::from(is_last));
        zlib.extend_from_slice(&blen.to_le_bytes());
        zlib.extend_from_slice(&(!blen).to_le_bytes());
        zlib.extend_from_slice(block);
        off = end;
        if is_last {
            break;
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(&PNG_SIG);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    push_png_chunk(&mut out, *b"IHDR", &ihdr);
    push_png_chunk(&mut out, *b"IDAT", &zlib);
    push_png_chunk(&mut out, *b"IEND", &[]);
    Ok(out)
}

fn push_png_chunk(out: &mut Vec<u8>, ctype: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(&ctype);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}
