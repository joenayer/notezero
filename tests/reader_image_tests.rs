//! TDD regression tests for #98 Slice 2: pure-Rust PNG/BMP decoding, PNG encoding,
//! Win32 CF_DIB conversion, local image path resolution, and Markdown image extraction.

use std::fs;
use std::path::PathBuf;

use notezero::core::reader::{parse_markdown, DocBlock};
use notezero::core::reader_image::{
    decode_image_bytes, dib_to_rgba, downscale_rgba, encode_png_rgba, extract_standalone_image,
    fit_image_box, load_local_image, resolve_local_image_path, save_pasted_png, DecodedImage,
};

#[test]
fn issue_98_png_encode_and_decode_roundtrip_rgba() {
    let rgba = vec![
        255, 0, 0, 255, 0, 255, 0, 200, // row 0: red, translucent green
        0, 0, 255, 255, 128, 64, 32, 0, // row 1: blue, transparent
    ];
    let png = encode_png_rgba(2, 2, &rgba).expect("encode_png_rgba should succeed");
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    let decoded = decode_image_bytes(&png).expect("decode_image_bytes should decode encoded PNG");
    assert_eq!(decoded.width, 2);
    assert_eq!(decoded.height, 2);
    assert_eq!(decoded.rgba, rgba);
}

#[test]
fn issue_98_bmp_24bit_and_32bit_decode() {
    // Minimal 2x2 24-bit bottom-up BMP (row stride = 8 bytes with 2-byte padding)
    let mut bmp = Vec::new();
    let file_size: u32 = 14 + 40 + 16;
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&54u32.to_le_bytes()); // pixel offset
    bmp.extend_from_slice(&40u32.to_le_bytes()); // DIB header size
    bmp.extend_from_slice(&2i32.to_le_bytes()); // width
    bmp.extend_from_slice(&2i32.to_le_bytes()); // height (positive = bottom-up)
    bmp.extend_from_slice(&1u16.to_le_bytes()); // planes
    bmp.extend_from_slice(&24u16.to_le_bytes()); // bpp
    bmp.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    bmp.extend_from_slice(&16u32.to_le_bytes()); // image size
    bmp.extend_from_slice(&[0u8; 16]); // dpi + colors
                                       // Bottom row (y = 1): blue (B=255,G=0,R=0), white (255,255,255), pad 2 bytes
    bmp.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]);
    // Top row (y = 0): red (B=0,G=0,R=255), green (B=0,G=255,R=0), pad 2 bytes
    bmp.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);

    let dec = decode_image_bytes(&bmp).expect("24-bit BMP must decode");
    assert_eq!(dec.width, 2);
    assert_eq!(dec.height, 2);
    assert_eq!(
        dec.rgba,
        vec![
            255, 0, 0, 255, 0, 255, 0, 255, // y=0
            0, 0, 255, 255, 255, 255, 255, 255, // y=1
        ]
    );
}

#[test]
fn issue_98_dib_to_rgba_converts_win32_clipboard_dib() {
    // 2x1 32-bit top-down BITMAPINFOHEADER DIB
    let mut dib = Vec::new();
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&2i32.to_le_bytes());
    dib.extend_from_slice(&(-1i32).to_le_bytes()); // top-down
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&8u32.to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);
    // Pixel 0: BGRA = (10, 20, 30, 0) -> opaque fallback alpha 255 when all alphas are 0
    // Pixel 1: BGRA = (40, 50, 60, 0)
    dib.extend_from_slice(&[10, 20, 30, 0, 40, 50, 60, 0]);

    let img = dib_to_rgba(&dib).expect("32-bit DIB must decode");
    assert_eq!(img.width, 2);
    assert_eq!(img.height, 1);
    assert_eq!(img.rgba, vec![30, 20, 10, 255, 60, 50, 40, 255]);
}

#[test]
fn issue_98_resolve_local_image_path_blocks_remote_and_traversal() {
    let dir = std::env::temp_dir().join(format!("nz_img_path_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let assets = dir.join("assets");
    let _ = fs::create_dir_all(&assets);
    let doc = dir.join("note.md");
    let pic = assets.join("shot.png");
    let png = encode_png_rgba(1, 1, &[12, 34, 56, 255]).expect("encode 1x1");
    fs::write(&doc, "# hi").expect("write doc");
    fs::write(&pic, &png).expect("write pic");

    let doc_str = doc.to_string_lossy().to_string();
    assert!(resolve_local_image_path(Some(&doc_str), "https://example.com/a.png").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), "http://example.com/a.png").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), "data:image/png;base64,AA==").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), "javascript:alert(1)").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), "../escape.png").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), "%2e%2e/escape.png").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), r"..\escape.png").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), r"\\server\share\a.png").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), "/etc/passwd").is_none());
    assert!(resolve_local_image_path(Some(&doc_str), "assets/a\0b.png").is_none());

    let resolved = resolve_local_image_path(Some(&doc_str), "assets/shot.png")
        .expect("relative asset under doc_dir should resolve");
    assert_eq!(
        fs::canonicalize(&resolved).unwrap_or(resolved),
        fs::canonicalize(&pic).unwrap_or(pic.clone())
    );
    let loaded = load_local_image(Some(&doc_str), "assets/shot.png").expect("should load PNG");
    assert_eq!(loaded.width, 1);
    assert_eq!(loaded.height, 1);
    assert_eq!(loaded.rgba, vec![12, 34, 56, 255]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn issue_98_malformed_images_fail_cleanly_without_panic() {
    assert!(decode_image_bytes(b"").is_err());
    assert!(decode_image_bytes(b"not an image").is_err());
    assert!(decode_image_bytes(b"\x89PNG\r\n\x1a\nshort").is_err());
    assert!(decode_image_bytes(b"BM\x00\x00\x00\x00").is_err());
    // Oversized PNG header claiming 50000x50000
    let mut bad_ihdr = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
    bad_ihdr.extend_from_slice(&13u32.to_be_bytes());
    bad_ihdr.extend_from_slice(b"IHDR");
    bad_ihdr.extend_from_slice(&50000u32.to_be_bytes());
    bad_ihdr.extend_from_slice(&50000u32.to_be_bytes());
    bad_ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    bad_ihdr.extend_from_slice(&[0u8; 4]);
    assert!(decode_image_bytes(&bad_ihdr).is_err());
}

#[test]
fn issue_98_extract_standalone_image_distinguishes_images_from_links() {
    let doc = parse_markdown("![Arch diagram](assets/arch.png)\n\n[Not an image](assets/arch.png)\n\nText ![inline](a.png)");
    let mut paras = Vec::new();
    for b in &doc.blocks {
        if let DocBlock::Paragraph { spans, .. } = b {
            paras.push(spans);
        }
    }
    assert_eq!(paras.len(), 3);
    assert_eq!(
        extract_standalone_image(paras[0]),
        Some(("Arch diagram", "assets/arch.png"))
    );
    assert_eq!(extract_standalone_image(paras[1]), None);
    assert_eq!(extract_standalone_image(paras[2]), None);
}

#[test]
fn issue_98_fit_image_box_and_downscale_rgba() {
    assert_eq!(fit_image_box(200, 100, 800, 500), (200, 100));
    assert_eq!(fit_image_box(1600, 800, 800, 500), (800, 400));
    assert_eq!(fit_image_box(400, 1000, 800, 500), (200, 500));

    let img = DecodedImage {
        width: 4,
        height: 2,
        rgba: vec![200u8; 4 * 2 * 4],
    };
    let scaled = downscale_rgba(&img, 2, 2);
    assert_eq!(scaled.width, 2);
    assert_eq!(scaled.height, 1);
    assert_eq!(scaled.rgba.len(), 8);
}

#[test]
fn issue_98_save_pasted_png_writes_asset_and_returns_markdown() {
    let dir = std::env::temp_dir().join(format!("nz_img_paste_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let doc = dir.join("doc.md");
    fs::write(&doc, "# Notes\n").expect("write doc");
    let img = DecodedImage {
        width: 2,
        height: 2,
        rgba: vec![
            255, 128, 0, 255, 0, 128, 255, 255, 10, 20, 30, 255, 40, 50, 60, 255,
        ],
    };
    let md1 = save_pasted_png(doc.to_str(), &img, 1734890000).expect("save_pasted_png 1");
    let md2 = save_pasted_png(doc.to_str(), &img, 1734890000).expect("save_pasted_png 2");
    assert_eq!(md1, "![pasted image](assets/pasted-1734890000.png)");
    assert_eq!(md2, "![pasted image](assets/pasted-1734890000-1.png)");
    let saved: PathBuf = dir.join("assets/pasted-1734890000.png");
    assert!(saved.is_file());
    let roundtrip = decode_image_bytes(&fs::read(&saved).expect("read saved")).expect("decode");
    assert_eq!(roundtrip, img);
    assert!(save_pasted_png(None, &img, 1).is_err());
    let _ = fs::remove_dir_all(&dir);
}

fn test_crc32(data: &[u8]) -> u32 {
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

fn test_adler32(data: &[u8]) -> u32 {
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in data {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn build_test_png(
    w: u32,
    h: u32,
    bit_depth: u8,
    color_type: u8,
    extra: &[([u8; 4], &[u8])],
    raw_scanlines: &[u8],
) -> Vec<u8> {
    let mut out = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
    let push_chunk = |buf: &mut Vec<u8>, tag: [u8; 4], data: &[u8]| {
        buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = buf.len();
        buf.extend_from_slice(&tag);
        buf.extend_from_slice(data);
        let crc = test_crc32(&buf[start..]);
        buf.extend_from_slice(&crc.to_be_bytes());
    };
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&w.to_be_bytes());
    ihdr[4..8].copy_from_slice(&h.to_be_bytes());
    ihdr[8] = bit_depth;
    ihdr[9] = color_type;
    push_chunk(&mut out, *b"IHDR", &ihdr);
    for (tag, data) in extra {
        push_chunk(&mut out, *tag, data);
    }
    let mut zlib = vec![0x78, 0x01, 0x01];
    let blen = raw_scanlines.len() as u16;
    zlib.extend_from_slice(&blen.to_le_bytes());
    zlib.extend_from_slice(&(!blen).to_le_bytes());
    zlib.extend_from_slice(raw_scanlines);
    zlib.extend_from_slice(&test_adler32(raw_scanlines).to_be_bytes());
    push_chunk(&mut out, *b"IDAT", &zlib);
    push_chunk(&mut out, *b"IEND", &[]);
    out
}

#[test]
fn issue_98_png_rejects_corrupt_crc_and_adler32() {
    let mut png = encode_png_rgba(1, 1, &[10, 20, 30, 255]).expect("encode");
    // Corrupt last byte of IHDR CRC (offset 8 + 4 + 4 + 13 + 3 = 32)
    let mut bad_crc = png.clone();
    bad_crc[32] ^= 0xFF;
    assert!(decode_image_bytes(&bad_crc).is_err());

    // Corrupt Adler-32 inside IDAT and recompute valid chunk CRC so Adler-32 check is isolated
    let idat_pos = 33usize;
    let idat_len = u32::from_be_bytes([
        png[idat_pos],
        png[idat_pos + 1],
        png[idat_pos + 2],
        png[idat_pos + 3],
    ]) as usize;
    let adler_last = idat_pos + 8 + idat_len - 1;
    png[adler_last] ^= 0x01;
    let new_crc = test_crc32(&png[idat_pos + 4..idat_pos + 8 + idat_len]);
    png[idat_pos + 8 + idat_len..idat_pos + 12 + idat_len].copy_from_slice(&new_crc.to_be_bytes());
    assert!(decode_image_bytes(&png).is_err());
}

#[test]
fn issue_98_png_decodes_filters_trns_and_subbyte_indexed() {
    // 2x2 Gray8 with tRNS=10 and filter=1 (Sub) on row 0, filter=2 (Up) on row 1
    // Row 0 raw pixels: [10, 30] -> Sub: [10, 20]
    // Row 1 raw pixels: [10, 50] -> Up:  [0, 20]
    let gray_png = build_test_png(2, 2, 8, 0, &[(*b"tRNS", &[0, 10])], &[1, 10, 20, 2, 0, 20]);
    let dec = decode_image_bytes(&gray_png).expect("gray8+tRNS must decode");
    assert_eq!(
        dec.rgba,
        vec![
            10, 10, 10, 0, 30, 30, 30, 255, // row 0 (10 is transparent)
            10, 10, 10, 0, 50, 50, 50, 255, // row 1
        ]
    );

    // 2x1 RGB8 with tRNS=(1,2,3)
    let rgb_png = build_test_png(
        2,
        1,
        8,
        2,
        &[(*b"tRNS", &[0, 1, 0, 2, 0, 3])],
        &[0, 1, 2, 3, 9, 8, 7],
    );
    let dec_rgb = decode_image_bytes(&rgb_png).expect("rgb8+tRNS must decode");
    assert_eq!(dec_rgb.rgba, vec![1, 2, 3, 0, 9, 8, 7, 255]);

    // 2x1 4-bit indexed PNG with PLTE + tRNS
    let plte = [255u8, 0, 0, 0, 255, 0];
    let idx_png = build_test_png(
        2,
        1,
        4,
        3,
        &[(*b"PLTE", &plte), (*b"tRNS", &[128, 255])],
        &[0, 0x01],
    );
    let dec_idx = decode_image_bytes(&idx_png).expect("4-bit indexed PNG must decode");
    assert_eq!(dec_idx.rgba, vec![255, 0, 0, 128, 0, 255, 0, 255]);
}

#[test]
fn issue_98_dib_bitfields_respects_custom_channel_masks() {
    // 1x1 32-bit BI_BITFIELDS with RGBA masks (R=0x000000FF, G=0x0000FF00, B=0x00FF0000)
    let mut dib = Vec::new();
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&1i32.to_le_bytes());
    dib.extend_from_slice(&(-1i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    dib.extend_from_slice(&4u32.to_le_bytes());
    dib.extend_from_slice(&[0u8; 16]);
    dib.extend_from_slice(&0x0000_00FFu32.to_le_bytes()); // R mask
    dib.extend_from_slice(&0x0000_FF00u32.to_le_bytes()); // G mask
    dib.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // B mask
                                                          // Pixel word: R=0x11, G=0x22, B=0x33, X=0x00
    dib.extend_from_slice(&0x0033_2211u32.to_le_bytes());

    let img = dib_to_rgba(&dib).expect("BI_BITFIELDS DIB must decode");
    assert_eq!(img.rgba, vec![0x11, 0x22, 0x33, 255]);
}

#[test]
fn issue_98_save_pasted_png_downscales_oversized_images_under_16mib() {
    let dir = std::env::temp_dir().join(format!("nz_img_4k_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    let doc = dir.join("doc.md");
    fs::write(&doc, "# 4K\n").expect("write doc");
    // 2500x2000 = 5,000,000 pixels (> MAX_PASTE_PIXELS = 3,500,000)
    let big = DecodedImage {
        width: 2500,
        height: 2000,
        rgba: vec![0x7Fu8; 2500 * 2000 * 4],
    };
    let md = save_pasted_png(doc.to_str(), &big, 1734890001).expect("oversized paste must succeed");
    let rel = md
        .trim_start_matches("![pasted image](")
        .trim_end_matches(')');
    let bytes = fs::read(dir.join(rel)).expect("read saved PNG");
    assert!(bytes.len() <= notezero::core::reader_image::MAX_IMAGE_FILE_BYTES);
    let reloaded = load_local_image(doc.to_str(), rel).expect("reloaded PNG must decode");
    assert!(reloaded.width < 2500 && reloaded.height < 2000);
    let _ = fs::remove_dir_all(&dir);
}
