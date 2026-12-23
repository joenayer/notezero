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

    for obj_id in 1..count {
        let entry = lines.next().expect("xref entry");
        assert_eq!(
            entry.len(),
            19,
            "xref entry (excluding LF) must be 19 bytes (20 bytes with LF): {entry:?}"
        );
        let off: usize = entry[..10].parse().expect("10-digit xref offset");
        let expected = format!("{obj_id} 0 obj\n");
        assert!(
            pdf[off..].starts_with(expected.as_bytes()),
            "xref offset {off} for obj {obj_id} did not start with {expected:?}"
        );
    }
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
    assert!(!s.contains("/Count 1\n"), "page count must exceed 1");
}

#[test]
fn pdf_export_escapes_hostile_pdf_operators_and_unicode_safely() {
    let md = "# Title (with parens) \\backslash\n\n\
Hostile ) Tj /F9 99 Tf (INJECTED\n\n\
Unicode math: α + β ≤ γ — “quotes” • 🚀\n\n";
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
