use notezero::core::cli::{help_text, parse_cli_args, CliCommand};
use notezero::core::image_codec::encode_png_rgba;
use notezero::core::reader::{export_pdf, export_pdf_with_base, parse_document, parse_markdown};

/// Parses the PDF `xref` table and verifies every object offset points to `<id> 0 obj`.
fn assert_valid_pdf_xref(pdf: &[u8]) {
    assert!(
        pdf.starts_with(b"%PDF-1.4\n"),
        "PDF must begin with %PDF-1.4 header"
    );
    let text = String::from_utf8_lossy(pdf);
    assert!(text.ends_with("%%EOF\n"), "PDF must end with %%EOF\\n");

    let startxref_pos = text
        .rfind("startxref\n")
        .expect("PDF must contain startxref");
    let after = &text[startxref_pos + "startxref\n".len()..];
    let xref_offset: usize = after
        .lines()
        .next()
        .expect("startxref offset line")
        .trim()
        .parse()
        .expect("numeric startxref offset");

    assert!(
        pdf[xref_offset..].starts_with(b"xref\n"),
        "startxref offset {xref_offset} must point directly to xref"
    );

    let xref_tail = String::from_utf8_lossy(&pdf[xref_offset..]);
    let xref_end = xref_tail.find("startxref\n").expect("startxref after xref");
    let xref_str = &xref_tail[..xref_end];
    let mut lines = xref_str.lines();
    assert_eq!(lines.next(), Some("xref"));
    let header = lines.next().expect("xref subsection header");
    let mut parts = header.split_whitespace();
    let start_id: usize = parts.next().unwrap().parse().unwrap();
    let count: usize = parts.next().unwrap().parse().unwrap();
    assert_eq!(start_id, 0);
    assert!(count >= 6, "PDF should contain at least 6 objects");

    // Object 0 is the free head entry.
    let obj0 = lines.next().expect("xref entry 0");
    assert_eq!(obj0, "0000000000 65535 f ");

    let mut obj_offsets = Vec::with_capacity(count);
    obj_offsets.push(0usize);
    for obj_id in 1..count {
        let entry = lines.next().expect("xref entry");
        assert_eq!(
            entry.len(),
            19,
            "xref entry (excluding LF) must be 19 bytes (20 bytes with LF): {entry:?}"
        );
        assert_eq!(
            &entry[10..],
            " 00000 n ",
            "xref entry for obj {obj_id} must be in-use generation 0: {entry:?}"
        );
        let off: usize = entry[..10].parse().expect("10-digit xref offset");
        let expected = format!("{obj_id} 0 obj\n");
        assert!(
            pdf[off..].starts_with(expected.as_bytes()),
            "xref offset {off} for obj {obj_id} did not start with {expected:?}"
        );
        obj_offsets.push(off);
    }

    assert!(
        xref_str.contains(&format!("/Size {count}")),
        "trailer must declare /Size {count}"
    );
    assert!(xref_str.contains("/Root 1 0 R"));
    assert!(xref_str.contains("/Info 7 0 R"));

    // Verify every stream object's declared `/Length N` matches the exact byte span between
    // `stream\n` and `endstream`.
    let mut verified_streams = 0usize;
    for obj_id in 1..count {
        let start = obj_offsets[obj_id];
        let end = obj_offsets.get(obj_id + 1).copied().unwrap_or(xref_offset);
        let slice = &pdf[start..end];
        let obj_text = String::from_utf8_lossy(slice);
        if let Some(len_pos) = obj_text.find("/Length ") {
            let digits: String = obj_text[len_pos + "/Length ".len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            let declared_len: usize = digits.parse().expect("numeric /Length");
            let stream_marker = b"stream\n";
            let stream_start = slice
                .windows(stream_marker.len())
                .position(|w| w == stream_marker)
                .expect("stream\\n marker")
                + stream_marker.len();
            let tail = slice
                .get(stream_start + declared_len..)
                .expect("stream payload must fit within object slice");
            assert!(
                tail.starts_with(b"endstream") || tail.starts_with(b"\nendstream"),
                "obj {obj_id} /Length {declared_len} must end directly before endstream"
            );
            verified_streams += 1;
        }
    }
    assert!(
        verified_streams >= 1,
        "PDF must contain at least one verified content stream"
    );
}

#[test]
fn pdf_export_produces_valid_structure_and_blocks() {
    let md = "\
---
title: Quarterly Spec
author: NoteZero
---

# Architecture Overview

This paragraph has **bold**, *italic*, `inline_code`, and a [link](https://example.com).

> [!TIP]
> Native PDF export needs zero browser dependencies.

- First bullet
- [x] Shipped task
- [ ] Pending task

1. Step one
2. Step two

```rust
fn main() {
    println!(\"hello (pdf)\");
}
```

| Feature | Status |
| --- | --- |
| Mermaid | Ready |
| LaTeX Math | Ready |

$$
E = mc^2
$$

---
";
    let doc = parse_markdown(md);
    let pdf = export_pdf(&doc, "Architecture Overview");
    assert_valid_pdf_xref(&pdf);

    let s = String::from_utf8_lossy(&pdf);
    assert!(s.contains("/Type /Catalog"));
    assert!(s.contains("/Type /Pages"));
    assert!(s.contains("/Type /Page"));
    assert!(s.contains("/BaseFont /Helvetica"));
    assert!(s.contains("/BaseFont /Helvetica-Bold"));
    assert!(s.contains("/BaseFont /Helvetica-Oblique"));
    assert!(s.contains("/BaseFont /Courier"));
    assert!(s.contains("/Outlines"));
    assert!(s.contains("(Architecture Overview)"));
    assert!(s.contains("Page 1 / 1"));
    assert!(s.contains("[x] Shipped task"));
    assert!(s.contains("E = mc^2"));
}

#[test]
fn pdf_export_paginates_long_documents_across_multiple_pages() {
    let mut md = String::from("# Long Report\n\n");
    for i in 1..=90 {
        md.push_str(&format!(
            "Paragraph {i}: NoteZero renders clean multi-page PDF documents without external crates or browser engines.\n\n"
        ));
    }
    let doc = parse_markdown(&md);
    let pdf = export_pdf(&doc, "Long Report");
    assert_valid_pdf_xref(&pdf);

    let s = String::from_utf8_lossy(&pdf);
    assert!(s.contains("Page 1 / "), "must include page 1 footer");
    assert!(
        s.contains("Page 2 / "),
        "long document must paginate to page 2+"
    );
    let pages_dict_start = s.find("/Type /Pages").expect("must contain /Type /Pages");
    let pages_dict_end = pages_dict_start
        + s[pages_dict_start..]
            .find(">>")
            .expect("closing >> on /Pages dict");
    let pages_dict = &s[pages_dict_start..pages_dict_end];
    let count_pos = pages_dict.find("/Count ").expect("/Pages must have /Count");
    let count_digits: String = pages_dict[count_pos + "/Count ".len()..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let page_count: usize = count_digits.parse().expect("numeric /Pages /Count");
    assert!(page_count > 1, "page count must exceed 1, got {page_count}");
}

#[test]
fn pdf_export_near_bottom_code_block_does_not_create_single_line_orphan_page() {
    // Fill page 1 close to the bottom margin so a 10-line code block crosses onto page 2.
    // All 10 code lines must fit cleanly on page 2 rather than spawning a 1-line orphan page 2
    // followed by page 3.
    let mut md = String::from("# Near-Bottom Code Pagination\n\n");
    for i in 1..=33 {
        md.push_str(&format!("Filler paragraph {i}.\n\n"));
    }
    md.push_str("```rust\n");
    for i in 1..=10 {
        md.push_str(&format!("let line_{i} = {i};\n"));
    }
    md.push_str("```\n");

    let doc = parse_markdown(&md);
    let pdf = export_pdf(&doc, "Near-Bottom Code Pagination");
    assert_valid_pdf_xref(&pdf);

    let s = String::from_utf8_lossy(&pdf);
    assert!(
        s.contains("Page 2 / 2"),
        "10-line code block near bottom of page 1 must fit cleanly on page 2 of 2 (no 3rd page)"
    );
    assert!(
        !s.contains("Page 3 / "),
        "must not split into a 1-line orphan page"
    );
}

#[test]
fn pdf_export_escapes_hostile_pdf_operators_and_unicode_safely() {
    let md = "# Title (with parens) \\backslash\n\n\
Hostile ) Tj /F9 99 Tf (INJECTED\n\n\
Unicode math: α + β ≤ γ — “quotes” • 🚀\x07\n\n";
    let doc = parse_markdown(md);
    let pdf = export_pdf(&doc, "Hostile ) (Title\\");
    assert_valid_pdf_xref(&pdf);

    let s = String::from_utf8_lossy(&pdf);
    // Parentheses and backslashes inside user text must be escaped so raw operators cannot inject.
    assert!(
        s.contains(r"Hostile \) Tj /F9 99 Tf \(INJECTED"),
        "parentheses in user text must be escaped inside PDF string literals"
    );
    assert!(
        s.contains(r"/Title (Hostile \) \(Title\\)"),
        "title metadata must escape parens and backslashes"
    );
    assert!(
        s.contains("/F5 10 Tf (a) Tj")
            && s.contains("/F5 10 Tf (b) Tj")
            && s.contains("/F5 10 Tf (\\243) Tj")
            && s.contains("/F5 10 Tf (g) Tj")
            && s.contains("-- ")
            && s.contains("\"quotes\"")
            && s.contains("* ?"),
        "Greek/math glyphs must use /F5 Symbol while typographic punctuation transliterates cleanly"
    );
    assert!(
        !pdf.contains(&0x07),
        "control bytes must be stripped from PDF output"
    );
}

#[test]
fn pdf_export_handles_empty_and_non_markdown_formats_without_panicking() {
    let empty_doc = parse_markdown("");
    let empty_pdf = export_pdf(&empty_doc, "");
    assert_valid_pdf_xref(&empty_pdf);

    let json_text = r#"{"name": "notezero", "sub_1mb": true}"#;
    let json_doc = parse_document(json_text, Some("config.json"));
    let json_pdf = export_pdf(&json_doc, "config.json");
    assert_valid_pdf_xref(&json_pdf);

    let huge_word = "x".repeat(5000);
    let huge_doc = parse_markdown(&huge_word);
    let huge_pdf = export_pdf(&huge_doc, "Huge Line");
    assert_valid_pdf_xref(&huge_pdf);
}

#[test]
fn cli_export_pdf_parses_valid_and_rejects_missing_paths() {
    let args = |xs: &[&str]| xs.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        parse_cli_args(&args(&["--export-pdf", "notes.md", "notes.pdf"])),
        CliCommand::ExportPdf {
            input: "notes.md".to_string(),
            output: "notes.pdf".to_string(),
        }
    );
    assert!(matches!(
        parse_cli_args(&args(&["--export-pdf"])),
        CliCommand::Error(_)
    ));
    assert!(matches!(
        parse_cli_args(&args(&["--export-pdf", "notes.md"])),
        CliCommand::Error(_)
    ));
    assert!(help_text().contains("--export-pdf"));
}

struct TempDirGuard(std::path::PathBuf);

impl TempDirGuard {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{name}_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_export_pdf_writes_valid_pdf_file_end_to_end() {
    let dir = TempDirGuard::new("notezero_pdf_e2e");
    let in_path = dir.path().join("spec.md");
    let out_path = dir.path().join("spec.pdf");
    std::fs::write(&in_path, "# Release Spec\n\nShipped cleanly.\n").unwrap();

    let exe = env!("CARGO_BIN_EXE_notezero");
    let status = std::process::Command::new(exe)
        .args([
            "--export-pdf",
            in_path.to_str().unwrap(),
            out_path.to_str().unwrap(),
        ])
        .status()
        .expect("run notezero --export-pdf");
    assert!(status.success(), "--export-pdf exited with {status}");

    let pdf = std::fs::read(&out_path).expect("read generated pdf");
    assert_valid_pdf_xref(&pdf);
}

fn make_minimal_bmp_24(width: u32, height: u32, r: u8, g: u8, b: u8) -> Vec<u8> {
    let row_stride = (width as usize * 3).div_ceil(4) * 4;
    let pixel_bytes = row_stride * height as usize;
    let file_size = 54 + pixel_bytes;
    let mut out = vec![0u8; file_size];
    out[0..2].copy_from_slice(b"BM");
    out[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&width.to_le_bytes());
    out[22..26].copy_from_slice(&height.to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    out[34..38].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());
    for y in 0..height as usize {
        for x in 0..width as usize {
            let off = 54 + y * row_stride + x * 3;
            out[off] = b;
            out[off + 1] = g;
            out[off + 2] = r;
        }
    }
    out
}

fn decode_pdf_rle(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < data.len() {
        let len = data[i];
        i += 1;
        if len == 128 {
            break;
        } else if len < 128 {
            let count = len as usize + 1;
            out.extend_from_slice(&data[i..i + count]);
            i += count;
        } else {
            let count = 257 - len as usize;
            let val = data[i];
            i += 1;
            out.resize(out.len() + count, val);
        }
    }
    out
}

#[test]
fn pdf_export_embeds_local_png_and_bmp_as_xobject_images() {
    let dir = TempDirGuard::new("notezero_pdf_img");
    let png = encode_png_rgba(8, 6, &[40, 120, 220, 255].repeat(48)).unwrap();
    std::fs::write(dir.path().join("chart.png"), png).unwrap();
    std::fs::write(
        dir.path().join("logo.bmp"),
        make_minimal_bmp_24(6, 4, 20, 180, 90),
    )
    .unwrap();

    let md_path = dir.path().join("report.md");
    let md = "# Visual Report\n\n![Revenue Chart](chart.png)\n\n![Brand Logo](logo.bmp)\n";
    let doc = parse_markdown(md);
    let pdf = export_pdf_with_base(&doc, "Visual Report", md_path.to_str());
    assert_valid_pdf_xref(&pdf);

    let s = String::from_utf8_lossy(&pdf);
    assert!(
        s.contains("/XObject"),
        "Page resources must declare /XObject"
    );
    assert_eq!(
        s.matches("/Subtype /Image").count(),
        2,
        "Both local PNG and BMP must be embedded as PDF Image XObjects"
    );
    assert!(s.contains("/ColorSpace /DeviceRGB"));
    assert!(s.contains("/BitsPerComponent 8"));
    assert!(s.contains("/Im1 Do"));
    assert!(s.contains("/Im2 Do"));
    assert!(s.contains("(Revenue Chart)"));
    assert!(s.contains("(Brand Logo)"));
}

#[test]
fn pdf_export_blocks_path_traversal_and_remote_image_urls() {
    let root = TempDirGuard::new("notezero_pdf_sec");
    let sub = root.path().join("sub");
    let _ = std::fs::create_dir_all(&sub);
    let png = encode_png_rgba(4, 4, &[255, 0, 0, 255].repeat(16)).unwrap();
    std::fs::write(root.path().join("secret.png"), png).unwrap();

    let md_path = sub.join("doc.md");
    let md = "![Escape](../secret.png)\n\n![Remote](https://example.com/pic.png)\n";
    let doc = parse_markdown(md);
    let pdf = export_pdf_with_base(&doc, "Security", md_path.to_str());
    assert_valid_pdf_xref(&pdf);

    let s = String::from_utf8_lossy(&pdf);
    assert!(
        !s.contains("/Subtype /Image"),
        "Traversal and remote URLs must never be embedded as PDF images"
    );
}

#[test]
fn pdf_export_renders_visual_mermaid_and_display_math_as_vectors() {
    let md = "\
# Diagrams & Math

```mermaid
flowchart LR
  A[Input] --> B[PDF]
```

$$
\\frac{a + b}{c} = \\sqrt{x^2 + 1}
$$
";
    let doc = parse_markdown(md);
    let pdf = export_pdf(&doc, "Diagrams");
    assert_valid_pdf_xref(&pdf);

    let s = String::from_utf8_lossy(&pdf);
    assert!(
        s.contains(" re S"),
        "Mermaid/Math cards must draw crisp vector boxes"
    );
    assert!(
        s.contains(" l f"),
        "Mermaid arrows must draw filled vector arrowheads"
    );
    assert!(
        s.contains("(Input)") && s.contains("(PDF)"),
        "Mermaid node labels must render"
    );
    assert!(
        s.contains("3 Tr"),
        "Display math must include searchable invisible LaTeX text"
    );
    assert!(
        s.contains("\\frac") || s.contains("frac"),
        "Searchable LaTeX source must be preserved"
    );
}

#[test]
fn pdf_export_run_length_decode_roundtrip_and_alpha_composite() {
    let dir = TempDirGuard::new("notezero_pdf_rle");
    // 16x4 image: first pixel semi-transparent red (255,0,0,128) -> (255,127,127), remaining 63
    // pixels semi-transparent black (0,0,0,128) -> (127,127,127) over white, exercising both
    // asymmetric RGB channel ordering and /RunLengthDecode compression.
    let mut rgba = Vec::with_capacity(16 * 4 * 4);
    rgba.extend_from_slice(&[255u8, 0, 0, 128]);
    for _ in 1..(16 * 4) {
        rgba.extend_from_slice(&[0u8, 0, 0, 128]);
    }
    let png = encode_png_rgba(16, 4, &rgba).unwrap();
    std::fs::write(dir.path().join("alpha.png"), png).unwrap();

    let md_path = dir.path().join("a.md");
    let doc = parse_markdown("![Alpha](alpha.png)\n");
    let pdf = export_pdf_with_base(&doc, "Alpha", md_path.to_str());
    assert_valid_pdf_xref(&pdf);

    let marker = b"/Filter /RunLengthDecode /Length ";
    let pos = pdf
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("image with repeated pixels should use /RunLengthDecode compression");
    let after = &pdf[pos + marker.len()..];
    let len_str: String = after
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .map(|&b| b as char)
        .collect();
    let stream_len: usize = len_str.parse().unwrap();
    assert!(
        stream_len < 16 * 4 * 3,
        "RLE payload must shrink vs raw RGB"
    );
    let stream_tag = b"stream\n";
    let s_off = after
        .windows(stream_tag.len())
        .position(|w| w == stream_tag)
        .unwrap()
        + stream_tag.len();
    let decoded = decode_pdf_rle(&after[s_off..s_off + stream_len]);
    assert_eq!(decoded.len(), 16 * 4 * 3);
    assert_eq!(&decoded[0..3], &[255, 127, 127]);
    assert_eq!(&decoded[3..6], &[127, 127, 127]);
    assert_eq!(&decoded[decoded.len() - 3..], &[127, 127, 127]);
}

#[test]
fn cli_export_pdf_embeds_relative_png_from_input_dir() {
    let dir = TempDirGuard::new("notezero_pdf_cli_img");
    let png = encode_png_rgba(6, 6, &[10, 90, 200, 255].repeat(36)).unwrap();
    std::fs::write(dir.path().join("pic.png"), png).unwrap();
    let in_path = dir.path().join("notes.md");
    let out_path = dir.path().join("notes.pdf");
    std::fs::write(&in_path, "# Notes\n\n![Pic](pic.png)\n").unwrap();

    let exe = env!("CARGO_BIN_EXE_notezero");
    let status = std::process::Command::new(exe)
        .args([
            "--export-pdf",
            in_path.to_str().unwrap(),
            out_path.to_str().unwrap(),
        ])
        .status()
        .expect("run notezero --export-pdf");
    assert!(status.success());

    let pdf = std::fs::read(&out_path).unwrap();
    assert_valid_pdf_xref(&pdf);
    let s = String::from_utf8_lossy(&pdf);
    assert!(s.contains("/Subtype /Image"));
    assert!(s.contains("/Im1 Do"));
}
