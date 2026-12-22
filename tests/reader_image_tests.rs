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
    let dir = std::env::temp_dir().join("nz_img_path_test");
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
    let dir = std::env::temp_dir().join("nz_img_paste_test");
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
    let md = save_pasted_png(doc.to_str(), &img, 1734890000).expect("save_pasted_png");
    assert!(md.starts_with("![pasted image](assets/pasted-1734890000"));
    assert!(md.ends_with(".png)"));
    let rel = md
        .trim_start_matches("![pasted image](")
        .trim_end_matches(')');
    let saved: PathBuf = dir.join(rel);
    assert!(saved.is_file());
    let roundtrip = decode_image_bytes(&fs::read(&saved).expect("read saved")).expect("decode");
    assert_eq!(roundtrip, img);
    assert!(save_pasted_png(None, &img, 1).is_err());
    let _ = fs::remove_dir_all(&dir);
}
