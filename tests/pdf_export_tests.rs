use notezero::core::cli::{help_text, parse_cli_args, CliCommand};
use notezero::core::reader::{export_pdf, parse_document, parse_markdown};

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
            let endstream_marker = b"endstream";
            let endstream_pos = slice[stream_start..]
                .windows(endstream_marker.len())
                .position(|w| w == endstream_marker)
                .expect("endstream marker");
            assert_eq!(
                endstream_pos, declared_len,
                "obj {obj_id} /Length {declared_len} must match exact stream byte length {endstream_pos}"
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
        s.contains("<= ") && s.contains("-- ") && s.contains("\"quotes\"") && s.contains("* ?"),
        "Unicode symbols must transliterate cleanly into 7-bit ASCII WinAnsi subset"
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

#[test]
fn cli_export_pdf_writes_valid_pdf_file_end_to_end() {
    let dir = std::env::temp_dir().join(format!("notezero_pdf_e2e_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let in_path = dir.join("spec.md");
    let out_path = dir.join("spec.pdf");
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
    let _ = std::fs::remove_dir_all(&dir);
}
